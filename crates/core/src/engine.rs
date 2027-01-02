//! Job queue: concurrent execution, cancellation, and output-folder logic.
//!
//! Jobs run on a fixed pool of worker threads. Jobs report progress through
//! [`EngineEvent`]s; cancellation kills the child process and deletes the
//! partial output. Originals are never modified. All fallible operations
//! return structured [`Error`]s — library code never panics.

use crate::error::{Error, Result};
use crate::ffmpeg::{self, FfmpegBin};
use crate::registry::find_tool;
use crate::runtime;
use crate::tools::{convert, metadata};
use crate::types::{Category, Job, Options, OptionsExt, Tool, ToolKind};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// Outcome of a finished job.
#[derive(Debug)]
pub enum JobOutcome {
    Done(PathBuf),
    Cancelled,
    Failed(Error),
}

/// Events emitted by the engine, consumed by the UI (or tests).
#[derive(Debug)]
pub enum EngineEvent {
    Progress { job_id: u64, fraction: f32 },
    Finished { job_id: u64, outcome: JobOutcome },
}

struct Shared {
    queue: Mutex<VecDeque<(Job, Arc<AtomicBool>)>>,
    condvar: Condvar,
    cancellations: Mutex<HashMap<u64, Arc<AtomicBool>>>,
    /// Output paths reserved by queued/running jobs (issue #25).
    allocated: Mutex<HashSet<PathBuf>>,
    shutdown: AtomicBool,
}

/// Recover a poisoned lock: a panicking job must not take down the queue.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The job engine. Create with [`Engine::new`], submit jobs with
/// [`Engine::submit`], and consume events from the returned receiver.
pub struct Engine {
    shared: Arc<Shared>,
    /// Kept to hold the event channel open for the receiver.
    _event_tx: Sender<EngineEvent>,
    workers: Vec<JoinHandle<()>>,
    next_id: AtomicU64,
}

impl Engine {
    /// Start an engine with `concurrency` worker threads. Returns the engine
    /// and the event receiver.
    pub fn new(concurrency: usize) -> (Self, Receiver<EngineEvent>) {
        let (event_tx, event_rx) = channel();
        let shared = Arc::new(Shared {
            queue: Mutex::new(VecDeque::new()),
            condvar: Condvar::new(),
            cancellations: Mutex::new(HashMap::new()),
            allocated: Mutex::new(HashSet::new()),
            shutdown: AtomicBool::new(false),
        });
        let mut workers = Vec::new();
        for _ in 0..concurrency.max(1) {
            let shared = Arc::clone(&shared);
            let event_tx = event_tx.clone();
            workers.push(std::thread::spawn(move || worker_loop(shared, event_tx)));
        }
        (
            Engine {
                shared,
                _event_tx: event_tx,
                workers,
                next_id: AtomicU64::new(1),
            },
            event_rx,
        )
    }

    /// Build and queue a job. Returns the job id.
    pub fn submit(
        &self,
        tool_id: &str,
        input: &Path,
        options: Options,
        output_dir: Option<&Path>,
    ) -> Result<u64> {
        let job = build_job(tool_id, input, options, output_dir)?;
        Ok(self.enqueue(job))
    }

    /// Build and queue a multi-input job: several inputs combine into one
    /// output (e.g. photos into a single multi-page PDF). Returns the job id.
    pub fn submit_multi(
        &self,
        tool_id: &str,
        inputs: &[PathBuf],
        options: Options,
        output_dir: Option<&Path>,
    ) -> Result<u64> {
        let job = build_job_multi(tool_id, inputs, options, output_dir)?;
        Ok(self.enqueue(job))
    }

    fn enqueue(&self, mut job: Job) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        job.id = id;
        // Issue #25: reserve the output path before queueing — the
        // filesystem check in unique_output_path cannot see outputs that
        // queued jobs have not created yet.
        reserve_output(&mut lock_recover(&self.shared.allocated), &mut job);
        let cancel = Arc::new(AtomicBool::new(false));
        lock_recover(&self.shared.cancellations).insert(id, Arc::clone(&cancel));
        {
            // Hold the queue lock across the push and the notification:
            // notifying without the lock can miss a worker that is between
            // its predicate check and condvar.wait(), losing the wakeup.
            let mut queue = lock_recover(&self.shared.queue);
            queue.push_back((job, cancel));
            self.shared.condvar.notify_one();
        }
        id
    }

    /// Request cancellation of a queued or running job.
    pub fn cancel(&self, job_id: u64) {
        if let Some(flag) = lock_recover(&self.shared.cancellations).get(&job_id) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// Stop accepting work and join the worker threads.
    pub fn shutdown(mut self) {
        self.shutdown_impl();
    }

    fn shutdown_impl(&mut self) {
        {
            // Same lost-wakeup rule as submit(): set the flag and notify
            // while holding the queue lock, otherwise a worker between its
            // predicate check and wait() sleeps forever and join() hangs.
            let _queue = lock_recover(&self.shared.queue);
            self.shared.shutdown.store(true, Ordering::SeqCst);
            self.shared.condvar.notify_all();
        }
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl Drop for Engine {
    /// Issue #29: dropping the engine (e.g. the view closing) must not
    /// detach the worker threads — signal shutdown and join them just
    /// like `shutdown()`. Idempotent: `shutdown()` drains the handles,
    /// so the drop that follows is a no-op.
    fn drop(&mut self) {
        self.shutdown_impl();
    }
}

fn worker_loop(shared: Arc<Shared>, event_tx: Sender<EngineEvent>) {
    loop {
        let (job, cancel) = {
            let mut queue = lock_recover(&shared.queue);
            loop {
                if shared.shutdown.load(Ordering::SeqCst) && queue.is_empty() {
                    return;
                }
                if let Some(item) = queue.pop_front() {
                    break item;
                }
                queue = shared
                    .condvar
                    .wait(queue)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };

        let outcome = if cancel.load(Ordering::SeqCst) {
            JobOutcome::Cancelled
        } else {
            // A panicking job must surface as a readable failure, never
            // take down the worker silently.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execute_job(&job, &cancel, &event_tx)
            }))
            .unwrap_or_else(|_| JobOutcome::Failed(Error::Internal("the job panicked".to_string())))
        };
        lock_recover(&shared.cancellations).remove(&job.id);
        // The output file now exists (Done) or was cleaned up
        // (Failed/Cancelled), so the filesystem check covers future
        // submissions and the reservation can be released.
        lock_recover(&shared.allocated).remove(&job.output);
        let _ = event_tx.send(EngineEvent::Finished {
            job_id: job.id,
            outcome,
        });
    }
}

fn execute_job(job: &Job, cancel: &AtomicBool, event_tx: &Sender<EngineEvent>) -> JobOutcome {
    let result = run_job(job, cancel, event_tx);
    match result {
        Ok(()) => JobOutcome::Done(job.output.clone()),
        Err(Error::Cancelled) => {
            cleanup_output(&job.output);
            JobOutcome::Cancelled
        }
        Err(e) => {
            cleanup_output(&job.output);
            JobOutcome::Failed(e)
        }
    }
}

/// Resolve the runtime for a job: the capabilities declared when the job
/// was built when present (issue #23 — the same list the UI gated on),
/// else the tool-level caps (jobs constructed directly via `Job::new`).
/// Only call this at sites that resolve a runtime today; offline arms
/// (e.g. the privacy cleaner's image strip) must keep not resolving.
fn resolve_for_job(job: &Job, tool: &Tool) -> Result<runtime::Runtime> {
    if job.caps.is_empty() {
        runtime::resolve_for_tool(tool)
    } else {
        runtime::resolve_with_caps(&job.tool_id, &job.caps)
    }
}

fn run_job(job: &Job, cancel: &AtomicBool, event_tx: &Sender<EngineEvent>) -> Result<()> {
    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }
    let tool = find_tool(&job.tool_id)
        .ok_or_else(|| Error::InvalidInput(format!("unknown tool: {}", job.tool_id)))?;
    match tool.kind {
        ToolKind::Ffmpeg => {
            let rt = resolve_for_job(job, tool)?;
            let bin = &rt.bin;
            // Remux before re-encode: probe the input so the argument
            // builder can stream-copy when the codecs fit the target.
            let streams = ffmpeg::probe_streams(&bin.ffprobe, &job.input).ok();
            let remux_planned = streams
                .as_ref()
                .is_some_and(|s| convert::plan_remux(tool, s));
            let args = convert::build_ffmpeg_args(
                tool,
                &job.input,
                &job.output,
                &job.options,
                streams.as_ref(),
            )?;
            match run_ffmpeg_argv(job, cancel, event_tx, bin, args) {
                // A remux can still fail at runtime for reasons probing
                // cannot see; retry once with the re-encode plan before
                // surfacing the error.
                Err(Error::FfmpegFailed(_)) if remux_planned && !cancel.load(Ordering::SeqCst) => {
                    cleanup_output(&job.output);
                    let args = convert::build_ffmpeg_args(
                        tool,
                        &job.input,
                        &job.output,
                        &job.options,
                        None,
                    )?;
                    run_ffmpeg_argv(job, cancel, event_tx, bin, args)
                }
                other => other,
            }
        }
        ToolKind::Image => convert::run_image_tool(tool, job, cancel),
        ToolKind::Document => convert::run_document_tool(tool, job, cancel),
        ToolKind::Editor => run_editor_job(tool, job, cancel, event_tx),
        ToolKind::Metadata => run_metadata_job(tool, job, cancel, event_tx),
        ToolKind::Frames => {
            let rt = resolve_for_job(job, tool)?;
            crate::tools::frames::run_frames_tool(job, cancel, event_tx, &rt.bin)
        }
        other => Err(Error::Unsupported(format!(
            "tool '{}' ({:?}) is not implemented yet",
            tool.id, other
        ))),
    }
}

/// Editors that drive FFmpeg build their arguments after probing the input.
fn run_editor_job(
    tool: &Tool,
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
) -> Result<()> {
    match tool.id {
        "video-editor" | "audio-cropper" => {
            let rt = resolve_for_job(job, tool)?;
            let bin = &rt.bin;
            let info = ffmpeg::probe_streams(&bin.ffprobe, &job.input)?;
            let args = match tool.id {
                "video-editor" => crate::tools::editors::build_video_editor_args(
                    &job.input,
                    &job.output,
                    &job.options,
                    &info,
                )?,
                _ => crate::tools::editors::build_audio_cropper_args(
                    &job.input,
                    &job.output,
                    &job.options,
                    &info,
                )?,
            };
            run_ffmpeg_argv(job, cancel, event_tx, bin, args)
        }
        "image-resizer" => crate::tools::editors::run_image_resizer(job, cancel, event_tx),
        other => Err(Error::Unsupported(format!("unknown editor: {other}"))),
    }
}

/// The privacy cleaner: image formats are stripped in-process (lossless
/// segment/chunk rewriting); container formats remux through FFmpeg so
/// cancellation and progress work uniformly.
fn run_metadata_job(
    tool: &Tool,
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
) -> Result<()> {
    let ext = job
        .input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "mp4" | "mov" | "avif" => {
            let rt = resolve_for_job(job, tool)?;
            let args = metadata::remux_args(&job.input, &job.output);
            run_ffmpeg_argv(job, cancel, event_tx, &rt.bin, args)
        }
        _ => metadata::strip(&job.input, &job.output, cancel).map(|_report| ()),
    }
}

/// Run a prebuilt FFmpeg argument list with progress and cancellation.
pub(crate) fn run_ffmpeg_argv(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    bin: &FfmpegBin,
    args: Vec<String>,
) -> Result<()> {
    let duration = ffmpeg::probe_duration(&bin.ffprobe, &job.input).unwrap_or(0.0);
    let mut child = ffmpeg::spawn_monitored(&bin.ffmpeg, &args, duration)
        .map_err(|e| Error::FfmpegFailed(format!("failed to start: {e}")))?;

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.finish();
            return Err(Error::Cancelled);
        }
        if let Some(fraction) = child.poll_progress() {
            let _ = event_tx.send(EngineEvent::Progress {
                job_id: job.id,
                fraction,
            });
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(Error::FfmpegFailed(format!("wait failed: {e}"))),
        }
    }

    let (status, tail) = child
        .finish()
        .map_err(|e| Error::FfmpegFailed(format!("wait failed: {e}")))?;
    if status.success() {
        let _ = event_tx.send(EngineEvent::Progress {
            job_id: job.id,
            fraction: 1.0,
        });
        Ok(())
    } else {
        Err(Error::FfmpegFailed(tail.join("\n")))
    }
}

/// Build a job for a single input: validate it, resolve the output folder,
/// and pick a collision-free output path. `id` is assigned by the engine.
pub fn build_job(
    tool_id: &str,
    input: &Path,
    options: Options,
    output_dir: Option<&Path>,
) -> Result<Job> {
    build_job_multi(tool_id, &[input.to_path_buf()], options, output_dir)
}

/// Build a job for one or more inputs combining into one output. Every
/// input is validated; the output path is named after the first input.
/// `id` is assigned by the engine.
pub fn build_job_multi(
    tool_id: &str,
    inputs: &[PathBuf],
    options: Options,
    output_dir: Option<&Path>,
) -> Result<Job> {
    let tool = find_tool(tool_id)
        .ok_or_else(|| Error::InvalidInput(format!("unknown tool: {tool_id}")))?;
    let Some(first) = inputs.first() else {
        return Err(Error::InvalidInput("no input files".to_string()));
    };
    if inputs.len() > 1 && !tool.accepts_multi_input() {
        return Err(Error::InvalidInput(format!(
            "'{}' takes one input per job; only image → PDF tools combine several inputs",
            tool.title
        )));
    }
    for input in inputs {
        if !input.is_file() {
            return Err(Error::InvalidInput(format!(
                "input file not found: {}",
                input.display()
            )));
        }
        let ext = input
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !tool.input_formats.iter().any(|f| *f == ext) {
            return Err(Error::InvalidInput(format!(
                "'{}' does not accept .{} files",
                tool.title, ext
            )));
        }
    }
    let ext = first
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    // Phase D: the audio cropper's "Save as" option overrides the output
    // extension; "same" keeps the input extension. The encoder follows
    // the extension in build_audio_cropper_args.
    let out_ext = if tool.id == "audio-cropper" {
        match options.choice("format", "same").as_str() {
            "same" => ext.clone(),
            other => other.to_string(),
        }
    } else if tool.output_format == "same" {
        ext.clone()
    } else {
        tool.output_format.to_string()
    };
    let (dir, _warning) = resolve_output_dir(output_dir, tool)?;
    let output = if tool.id == "video-to-frames" {
        // Frames jobs output either a directory of JPGs or a single PDF.
        if options.choice("output", "folder") == "pdf" {
            unique_output_path(&dir, first, "pdf")
        } else {
            unique_frames_dir(&dir, first)
        }
    } else {
        unique_output_path(&dir, first, &out_ext)
    };
    // Issue #23: declare the capabilities this concrete job needs so the
    // runner resolves the same list the UI gated on.
    let caps = runtime::required_caps_for_job(tool, &ext, &out_ext, &options);
    let mut job = Job::with_inputs(0, tool_id, inputs.to_vec(), output, options)?;
    job.caps = caps;
    Ok(job)
}

/// Resolve the output directory: user-chosen, else the media-type default,
/// else `Downloads/FormatShift`. Returns the directory and an optional
/// warning to show the user.
pub fn resolve_output_dir(
    requested: Option<&Path>,
    tool: &Tool,
) -> Result<(PathBuf, Option<String>)> {
    if let Some(dir) = requested {
        if ensure_writable(dir).is_ok() {
            return Ok((dir.to_path_buf(), None));
        }
    }
    let default = default_output_dir(tool);
    if ensure_writable(&default).is_ok() {
        let warning = requested.map(|r| {
            format!(
                "'{}' is not writable; saving to {}",
                r.display(),
                default.display()
            )
        });
        return Ok((default, warning));
    }
    let fallback = home_dir()
        .map(|h| h.join("Downloads").join("FormatShift"))
        .unwrap_or_else(|| PathBuf::from("Downloads").join("FormatShift"));
    if ensure_writable(&fallback).is_ok() {
        return Ok((
            fallback.clone(),
            Some(format!(
                "no writable output folder found; saving to {}",
                fallback.display()
            )),
        ));
    }
    Err(Error::NoWritableOutput)
}

fn ensure_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(".formatshift-write-test");
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(&probe)?;
    Ok(())
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
}

/// Default output folder per media type, e.g. `Videos/FormatShift`.
pub fn default_output_dir(tool: &Tool) -> PathBuf {
    let home = home_dir().unwrap_or_else(|| PathBuf::from("."));
    let folder = match tool.category {
        Category::Video => "Videos",
        Category::Audio => "Music",
        Category::Image => "Pictures",
        Category::Documents => "Documents",
        Category::Editors => match tool.id {
            "video-editor" => "Videos",
            "audio-cropper" => "Music",
            _ => "Pictures",
        },
        Category::Utils => match tool.id {
            "video-to-frames" => "Videos",
            _ => "Pictures",
        },
    };
    home.join(folder).join("FormatShift")
}

/// Issue #25: reserve a job's output path against paths already
/// allocated to queued or running jobs. `unique_output_path` only
/// checks the filesystem, so two submissions made before a worker
/// creates its output would otherwise receive the same path (and one
/// job's cancellation cleanup could delete the other's output).
/// Picks the next `-N` variant when the candidate is taken; the
/// reservation is released by the worker when the job finishes.
fn reserve_output(allocated: &mut HashSet<PathBuf>, job: &mut Job) {
    if !allocated.contains(&job.output) && !job.output.exists() {
        allocated.insert(job.output.clone());
        return;
    }
    let dir = job
        .output
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_default();
    let stem = job
        .output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output")
        .to_string();
    // Issue #34: extensionless outputs (video-to-frames folder jobs)
    // are directories — keep the `-N` candidate extensionless too
    // instead of inventing an ".out" suffix.
    let ext = job.output.extension().and_then(|s| s.to_str());
    for i in 1..1000u32 {
        let name = match ext {
            Some(ext) => format!("{stem}-{i}.{ext}"),
            None => format!("{stem}-{i}"),
        };
        let candidate = dir.join(name);
        if !allocated.contains(&candidate) && !candidate.exists() {
            job.output = candidate.clone();
            allocated.insert(candidate);
            return;
        }
    }
    allocated.insert(job.output.clone());
}

/// Collision-free output path: `<stem>.<ext>`, appending `-1`, `-2`, ...
/// when the name is taken. Never returns the input path itself.
pub fn unique_output_path(dir: &Path, input: &Path, out_ext: &str) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("output");
    for i in 0..1000u32 {
        let name = if i == 0 {
            format!("{stem}.{out_ext}")
        } else {
            format!("{stem}-{i}.{out_ext}")
        };
        let candidate = dir.join(&name);
        if same_file(&candidate, input) {
            continue;
        }
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}-{}.{out_ext}", std::process::id()))
}

/// Collision-free directory for extracted frames: `<stem>_frames`,
/// appending `-1`, `-2`, ... when taken.
fn unique_frames_dir(dir: &Path, input: &Path) -> PathBuf {
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("frames");
    for i in 0..1000u32 {
        let name = if i == 0 {
            format!("{stem}_frames")
        } else {
            format!("{stem}_frames-{i}")
        };
        let candidate = dir.join(&name);
        if !candidate.exists() {
            return candidate;
        }
    }
    dir.join(format!("{stem}_frames-{}", std::process::id()))
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Remove a partial output file or directory (frames jobs output a folder).
fn cleanup_output(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::find_tool;

    fn tool(id: &str) -> &'static Tool {
        find_tool(id).expect("tool must exist")
    }

    #[test]
    fn drop_shuts_down_workers() {
        // Issue #29: dropping the engine must wake and join idle
        // workers instead of detaching them — this returns promptly
        // rather than hanging or leaking threads.
        let (engine, _rx) = Engine::new(2);
        drop(engine);
    }

    #[test]
    fn reserve_output_never_assigns_same_path_twice() {
        let dir =
            std::env::temp_dir().join(format!("formatshift-test-reserve-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();

        let mut a = build_job("mp4-to-gif", &input, Options::new(), Some(&dir)).unwrap();
        let mut b = build_job("mp4-to-gif", &input, Options::new(), Some(&dir)).unwrap();
        assert_eq!(a.output, b.output, "same candidate before reservation");

        let mut allocated = HashSet::new();
        reserve_output(&mut allocated, &mut a);
        reserve_output(&mut allocated, &mut b);
        assert_ne!(a.output, b.output, "issue #25: reservations must differ");

        // Once the first job finishes and releases its reservation, the
        // name is reusable (the file itself does not exist here).
        allocated.remove(&a.output);
        let mut c = build_job("mp4-to-gif", &input, Options::new(), Some(&dir)).unwrap();
        reserve_output(&mut allocated, &mut c);
        assert_eq!(c.output, a.output, "released name is reusable");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reserve_output_keeps_frames_dirs_extensionless() {
        // Issue #34: frames folder outputs are extensionless directories;
        // a collision must yield `<stem>_frames-1`, not `<stem>_frames-1.out`.
        let dir = std::env::temp_dir().join(format!(
            "formatshift-test-frames-reserve-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();

        // video-to-frames defaults to folder output.
        let mut a = build_job("video-to-frames", &input, Options::new(), Some(&dir)).unwrap();
        let mut b = build_job("video-to-frames", &input, Options::new(), Some(&dir)).unwrap();
        assert_eq!(a.output, dir.join("clip_frames"));
        assert_eq!(a.output, b.output, "same candidate before reservation");

        let mut allocated = HashSet::new();
        reserve_output(&mut allocated, &mut a);
        reserve_output(&mut allocated, &mut b);
        assert_eq!(
            b.output,
            dir.join("clip_frames-1"),
            "issue #34: extensionless naming preserved"
        );
        assert!(
            b.output.extension().is_none(),
            "directory job must not gain a file-like suffix"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unique_paths_skip_existing_and_input() {
        let dir =
            std::env::temp_dir().join(format!("formatshift-test-unique-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("clip.mp4");
        std::fs::write(&input, b"x").unwrap();

        // Same extension as input, same dir: must not overwrite the input.
        let out = unique_output_path(&dir, &input, "mp4");
        assert_eq!(out, dir.join("clip-1.mp4"));

        std::fs::write(dir.join("pic.png"), b"x").unwrap();
        std::fs::write(dir.join("pic-1.png"), b"x").unwrap();
        let out = unique_output_path(&dir, &dir.join("pic.jpg"), "png");
        assert_eq!(out, dir.join("pic-2.png"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_dirs_match_media_type() {
        assert!(default_output_dir(tool("mp4-to-gif")).ends_with("Videos/FormatShift"));
        assert!(default_output_dir(tool("wav-to-mp3")).ends_with("Music/FormatShift"));
        assert!(default_output_dir(tool("png-to-jpg")).ends_with("Pictures/FormatShift"));
        assert!(default_output_dir(tool("jpg-to-pdf")).ends_with("Documents/FormatShift"));
    }

    #[test]
    fn build_job_rejects_wrong_input_format() {
        let dir =
            std::env::temp_dir().join(format!("formatshift-test-buildjob-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("song.mp3");
        std::fs::write(&input, b"x").unwrap();
        let err = build_job("mp4-to-gif", &input, Options::new(), Some(&dir)).unwrap_err();
        assert!(
            err.to_string().contains("does not accept"),
            "unexpected: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_input_jobs_reject_empty_and_unsupported_tools() {
        let dir =
            std::env::temp_dir().join(format!("formatshift-test-multi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("a.jpg");
        let b = dir.join("b.jpg");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(&b, b"x").unwrap();

        // Empty input list: rejected at both construction levels.
        assert!(build_job_multi("jpg-to-pdf", &[], Options::new(), Some(&dir)).is_err());
        assert!(
            Job::with_inputs(0, "jpg-to-pdf", vec![], dir.join("out.pdf"), Options::new()).is_err()
        );

        // Several inputs for a single-input tool: rejected instead of
        // silently ignoring the extra inputs.
        for tool in ["mp4-to-gif", "image-resizer"] {
            let err = build_job_multi(tool, &[a.clone(), b.clone()], Options::new(), Some(&dir))
                .unwrap_err();
            assert!(
                err.to_string().contains("one input per job"),
                "{tool}: unexpected: {err}"
            );
        }

        // The image → PDF tools accept several inputs.
        assert!(build_job_multi(
            "jpg-to-pdf",
            &[a.clone(), b.clone()],
            Options::new(),
            Some(&dir)
        )
        .is_ok());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
