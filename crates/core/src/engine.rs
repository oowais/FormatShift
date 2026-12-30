//! Job queue: concurrent execution, cancellation, and output-folder logic.
//!
//! Jobs run on a fixed pool of worker threads. FFmpeg jobs report progress
//! through [`EngineEvent`]s; cancellation kills the child process and
//! deletes the partial output file. Originals are never modified.

use crate::ffmpeg::{self, FfmpegBin};
use crate::registry::find_tool;
use crate::tools::convert;
use crate::types::{Category, Job, Options, OptionsExt, Tool, ToolKind};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

/// Outcome of a finished job.
#[derive(Debug)]
pub enum JobOutcome {
    Done(PathBuf),
    Cancelled,
    Failed(String),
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
    shutdown: AtomicBool,
}

/// The job engine. Create with [`Engine::new`], submit jobs with
/// [`Engine::submit`], and consume events from the returned receiver.
pub struct Engine {
    shared: Arc<Shared>,
    /// Kept to hold the event channel open for the receiver.
    _event_tx: Sender<EngineEvent>,
    workers: Vec<JoinHandle<()>>,
    next_id: AtomicU64,
    ffmpeg: Option<FfmpegBin>,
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
            shutdown: AtomicBool::new(false),
        });
        let ffmpeg = ffmpeg::discover();
        let mut workers = Vec::new();
        for _ in 0..concurrency.max(1) {
            let shared = Arc::clone(&shared);
            let event_tx = event_tx.clone();
            let ffmpeg = ffmpeg.clone();
            workers.push(std::thread::spawn(move || {
                worker_loop(shared, event_tx, ffmpeg)
            }));
        }
        (
            Engine {
                shared,
                _event_tx: event_tx,
                workers,
                next_id: AtomicU64::new(1),
                ffmpeg,
            },
            event_rx,
        )
    }

    /// The discovered FFmpeg binaries, if any.
    pub fn ffmpeg(&self) -> Option<&FfmpegBin> {
        self.ffmpeg.as_ref()
    }

    /// Build and queue a job. Returns the job id.
    pub fn submit(
        &self,
        tool_id: &str,
        input: &Path,
        options: Options,
        output_dir: Option<&Path>,
    ) -> Result<u64, String> {
        let mut job = build_job(tool_id, input, options, output_dir)?;
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        job.id = id;
        let cancel = Arc::new(AtomicBool::new(false));
        self.shared
            .cancellations
            .lock()
            .expect("cancellations poisoned")
            .insert(id, Arc::clone(&cancel));
        self.shared
            .queue
            .lock()
            .expect("queue poisoned")
            .push_back((job, cancel));
        self.shared.condvar.notify_one();
        Ok(id)
    }

    /// Request cancellation of a queued or running job.
    pub fn cancel(&self, job_id: u64) {
        if let Some(flag) = self
            .shared
            .cancellations
            .lock()
            .expect("cancellations poisoned")
            .get(&job_id)
        {
            flag.store(true, Ordering::SeqCst);
        }
    }

    /// Stop accepting work and join the worker threads.
    pub fn shutdown(self) {
        self.shared.shutdown.store(true, Ordering::SeqCst);
        self.shared.condvar.notify_all();
        for worker in self.workers {
            let _ = worker.join();
        }
    }
}

fn worker_loop(
    shared: Arc<Shared>,
    event_tx: Sender<EngineEvent>,
    ffmpeg: Option<FfmpegBin>,
) {
    loop {
        let (job, cancel) = {
            let mut queue = shared.queue.lock().expect("queue poisoned");
            loop {
                if shared.shutdown.load(Ordering::SeqCst) && queue.is_empty() {
                    return;
                }
                if let Some(item) = queue.pop_front() {
                    break item;
                }
                queue = shared.condvar.wait(queue).expect("condvar poisoned");
            }
        };

        let outcome = if cancel.load(Ordering::SeqCst) {
            JobOutcome::Cancelled
        } else {
            // A panicking job must surface as a readable failure, never
            // take down the worker silently.
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                execute_job(&job, &cancel, &event_tx, ffmpeg.as_ref())
            }))
            .unwrap_or_else(|_| {
                JobOutcome::Failed("internal error: the job panicked".to_string())
            })
        };
        shared
            .cancellations
            .lock()
            .expect("cancellations poisoned")
            .remove(&job.id);
        let _ = event_tx.send(EngineEvent::Finished {
            job_id: job.id,
            outcome,
        });
    }
}

fn execute_job(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    ffmpeg: Option<&FfmpegBin>,
) -> JobOutcome {
    let result = match find_tool(&job.tool_id) {
        Some(tool) => match tool.kind {
            ToolKind::Ffmpeg => run_ffmpeg_job(tool, job, cancel, event_tx, ffmpeg),
            ToolKind::Image => {
                convert::run_image_tool(tool, &job.input, &job.output, &job.options)
            }
            ToolKind::Document => {
                convert::run_document_tool(tool, &job.input, &job.output, &job.options)
            }
            ToolKind::Editor => run_editor_job(tool, job, cancel, event_tx, ffmpeg),
            ToolKind::Metadata => {
                crate::tools::metadata::strip(&job.input, &job.output, ffmpeg)
                    .map(|_report| ())
            }
            ToolKind::Frames => ffmpeg
                .ok_or_else(|| {
                    "FFmpeg not found. Run binaries/fetch_binaries.sh (or install FFmpeg on PATH)."
                        .to_string()
                })
                .and_then(|bin| {
                    crate::tools::frames::run_frames_tool(job, cancel, event_tx, bin)
                }),
            other => Err(format!(
                "tool '{}' ({:?}) is not implemented yet",
                tool.id, other
            )),
        },
        None => Err(format!("unknown tool: {}", job.tool_id)),
    };

    match result {
        Ok(()) => JobOutcome::Done(job.output.clone()),
        Err(e) if e == "cancelled" => {
            cleanup_output(&job.output);
            JobOutcome::Cancelled
        }
        Err(e) => {
            cleanup_output(&job.output);
            JobOutcome::Failed(e)
        }
    }
}

/// Remove a partial output file or directory (frames jobs output a folder).
fn cleanup_output(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir_all(path);
}

fn run_ffmpeg_job(
    tool: &Tool,
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    ffmpeg: Option<&FfmpegBin>,
) -> Result<(), String> {
    let bin = ffmpeg.ok_or(
        "FFmpeg not found. Run binaries/fetch_binaries.sh (or install FFmpeg on PATH).",
    )?;
    let args = convert::build_ffmpeg_args(tool, &job.input, &job.output, &job.options)?;
    run_ffmpeg_argv(job, cancel, event_tx, bin, args)
}

/// Editors that drive FFmpeg build their arguments after probing the input.
fn run_editor_job(
    tool: &Tool,
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    ffmpeg: Option<&FfmpegBin>,
) -> Result<(), String> {
    match tool.id {
        "video-editor" | "audio-cropper" => {
            let bin = ffmpeg.ok_or(
                "FFmpeg not found. Run binaries/fetch_binaries.sh (or install FFmpeg on PATH).",
            )?;
            let info = ffmpeg::probe_media(&bin.ffprobe, &job.input)?;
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
        "image-resizer" => {
            crate::tools::editors::run_image_resizer(&job.input, &job.output, &job.options)
        }
        other => Err(format!("unknown editor: {other}")),
    }
}

/// Run a prebuilt FFmpeg argument list with progress and cancellation.
pub(crate) fn run_ffmpeg_argv(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    bin: &FfmpegBin,
    args: Vec<String>,
) -> Result<(), String> {
    let duration = ffmpeg::probe_duration(&bin.ffprobe, &job.input).unwrap_or(0.0);
    let mut child = ffmpeg::spawn_monitored(&bin.ffmpeg, &args, duration)
        .map_err(|e| format!("failed to start FFmpeg: {e}"))?;

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.finish();
            return Err("cancelled".to_string());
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
            Err(e) => return Err(format!("failed while waiting on FFmpeg: {e}")),
        }
    }

    let (status, tail) = child.finish();
    if status.success() {
        let _ = event_tx.send(EngineEvent::Progress {
            job_id: job.id,
            fraction: 1.0,
        });
        Ok(())
    } else {
        Err(format!("FFmpeg failed:\n{}", tail.join("\n")))
    }
}

/// Build a job for a tool: validate the input, resolve the output folder,
/// and pick a collision-free output path. `id` is assigned by the engine.
pub fn build_job(
    tool_id: &str,
    input: &Path,
    options: Options,
    output_dir: Option<&Path>,
) -> Result<Job, String> {
    let tool = find_tool(tool_id).ok_or_else(|| format!("unknown tool: {tool_id}"))?;
    if !input.is_file() {
        return Err(format!("input file not found: {}", input.display()));
    }
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    if !tool.input_formats.iter().any(|f| *f == ext) {
        return Err(format!("'{}' does not accept .{} files", tool.title, ext));
    }
    let (dir, _warning) = resolve_output_dir(output_dir, tool)?;
    let output = if tool.id == "video-to-frames" {
        // Frames jobs output either a directory of JPGs or a single PDF.
        if options.choice("output", "folder") == "pdf" {
            unique_output_path(&dir, input, "pdf")
        } else {
            unique_frames_dir(&dir, input)
        }
    } else {
        let out_ext = if tool.output_format == "same" {
            ext
        } else {
            tool.output_format.to_string()
        };
        unique_output_path(&dir, input, &out_ext)
    };
    Ok(Job::new(0, tool_id, input.to_path_buf(), output, options))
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

/// Resolve the output directory: user-chosen, else the media-type default,
/// else `Downloads/FormatShift`. Returns the directory and an optional
/// warning to show the user.
pub fn resolve_output_dir(
    requested: Option<&Path>,
    tool: &Tool,
) -> Result<(PathBuf, Option<String>), String> {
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
    Err("no writable output folder found".to_string())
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

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::find_tool;

    fn tool(id: &str) -> &'static Tool {
        find_tool(id).expect("tool must exist")
    }

    #[test]
    fn unique_paths_skip_existing_and_input() {
        let dir = std::env::temp_dir().join(format!("formatshift-test-unique-{}", std::process::id()));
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
        assert!(default_output_dir(tool("mp4-to-gif"))
            .ends_with("Videos/FormatShift"));
        assert!(default_output_dir(tool("wav-to-mp3"))
            .ends_with("Music/FormatShift"));
        assert!(default_output_dir(tool("png-to-jpg"))
            .ends_with("Pictures/FormatShift"));
        assert!(default_output_dir(tool("jpg-to-pdf"))
            .ends_with("Documents/FormatShift"));
    }

    #[test]
    fn build_job_rejects_wrong_input_format() {
        let dir = std::env::temp_dir().join(format!("formatshift-test-buildjob-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let input = dir.join("song.mp3");
        std::fs::write(&input, b"x").unwrap();
        let err = build_job("mp4-to-gif", &input, Options::new(), Some(&dir)).unwrap_err();
        assert!(err.contains("does not accept"), "unexpected: {err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
