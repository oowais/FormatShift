//! FFmpeg binary discovery, spawning, probing and progress parsing.
//!
//! FFmpeg is driven as an external binary via `std::process::Command` — no
//! FFI bindings. Discovery order: bundled binary (`binaries/` next to the
//! executable or the working directory), then system `PATH`.

use crate::error::{Error, Result};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;

/// How many stderr lines are kept for error reporting.
pub const STDERR_TAIL_LINES: usize = 20;

#[derive(Debug, Clone)]
pub struct FfmpegBin {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

/// One probed stream (codec type + name), in file order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamCodec {
    pub codec_type: String,
    pub codec_name: String,
}

/// Stream parameters probed from an input file (used by editors and for
/// remux-before-re-encode planning).
#[derive(Debug, Clone, Default)]
pub struct StreamInfo {
    /// Every stream in the file, in order. This is the single source of
    /// truth for remux planning — do not re-derive it from summaries.
    pub streams: Vec<StreamCodec>,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
}

/// Recover a poisoned mutex guard: a panicking job must not take down
/// unrelated workers.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Find ffmpeg/ffprobe: bundled first, then PATH.
pub fn discover() -> Option<FfmpegBin> {
    for dir in bundled_dirs() {
        let ffmpeg = exe_in(&dir, "ffmpeg");
        let ffprobe = exe_in(&dir, "ffprobe");
        if ffmpeg.is_file() && ffprobe.is_file() {
            return Some(FfmpegBin { ffmpeg, ffprobe });
        }
    }
    let ffmpeg = find_on_path("ffmpeg")?;
    let ffprobe = find_on_path("ffprobe")?;
    Some(FfmpegBin { ffmpeg, ffprobe })
}

/// Candidate bundled-binary directories, most specific first.
///
/// Walks up from both the executable and the working directory (up to 8
/// levels each) instead of assuming a fixed target/ layout depth — Cargo's
/// build-dir layout has changed across versions, and test binaries may live
/// at varying depths (deps/, build/<pkg>/<hash>/out/, ...).
fn bundled_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let mut push_ancestors = |start: Option<&Path>| {
        let mut dir = start;
        for _ in 0..8 {
            let Some(d) = dir else { break };
            dirs.push(d.join("binaries"));
            dir = d.parent();
        }
    };
    if let Ok(exe) = std::env::current_exe() {
        push_ancestors(exe.parent());
    }
    if let Ok(cwd) = std::env::current_dir() {
        push_ancestors(Some(cwd.as_path()));
    }
    dirs
}

fn exe_in(dir: &Path, name: &str) -> PathBuf {
    if cfg!(windows) {
        dir.join(format!("{name}.exe"))
    } else {
        dir.join(name)
    }
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = exe_in(&dir, name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Probe a media file's duration in seconds via ffprobe.
pub fn probe_duration(ffprobe: &Path, input: &Path) -> Result<f64> {
    let output = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
        ])
        .arg(input)
        .output()?;
    if !output.status.success() {
        return Err(Error::ProbeFailed(format!(
            "{} ({})",
            input.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .map_err(|_| Error::ProbeFailed("unparseable duration".to_string()))
}

/// Probe stream codecs, dimensions and duration in one ffprobe pass.
pub fn probe_streams(ffprobe: &Path, input: &Path) -> Result<StreamInfo> {
    let duration = probe_duration(ffprobe, input).unwrap_or(0.0);
    let output = Command::new(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(input)
        .output()?;
    if !output.status.success() {
        return Err(Error::ProbeFailed(format!(
            "{} ({})",
            input.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let mut info = StreamInfo {
        duration,
        ..Default::default()
    };
    // Key=value lines, grouped per stream: codec_name and codec_type arrive
    // in stream-dict order, so track the pending codec name and which stream
    // type the dimension lines belong to. Every stream is recorded, not
    // just the first of each type — remux planning needs the full list.
    let mut pending_codec: Option<String> = None;
    let mut current_is_video = false;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            "codec_name" => pending_codec = Some(value.to_string()),
            "codec_type" => {
                current_is_video = value == "video";
                info.streams.push(StreamCodec {
                    codec_type: value.to_string(),
                    codec_name: pending_codec.take().unwrap_or_default(),
                });
            }
            "width" if current_is_video && info.width == 0 => {
                info.width = value.parse().unwrap_or(0);
            }
            "height" if current_is_video && info.height == 0 => {
                info.height = value.parse().unwrap_or(0);
            }
            _ => {}
        }
    }
    Ok(info)
}

/// Parse one `-progress` line into (key, value).
pub fn parse_progress_line(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once('=')?;
    Some((key.trim(), value.trim()))
}

/// Map an `out_time_ms`/`out_time_us` value (microseconds, despite the
/// historical name) plus the total duration to a 0..=1 fraction.
pub fn progress_fraction(out_time_us: f64, duration_secs: f64) -> f32 {
    if duration_secs <= 0.0 {
        return 0.0;
    }
    (out_time_us / 1_000_000.0 / duration_secs).clamp(0.0, 1.0) as f32
}

/// A running FFmpeg child with progress and stderr monitoring.
pub struct MonitoredChild {
    child: Child,
    stderr_tail: Arc<Mutex<VecDeque<String>>>,
    progress_rx: Receiver<f32>,
    readers: Vec<JoinHandle<()>>,
}

/// Spawn FFmpeg with `-progress pipe:1 -nostats` prepended to `args`
/// (which must not contain global flags; they start at `-i`).
pub fn spawn_monitored(
    ffmpeg: &Path,
    args: &[String],
    duration_secs: f64,
) -> std::io::Result<MonitoredChild> {
    let mut full_args: Vec<String> = vec![
        "-y".into(),
        "-progress".into(),
        "pipe:1".into(),
        "-nostats".into(),
    ];
    full_args.extend(args.iter().cloned());

    let mut child = Command::new(ffmpeg)
        .args(&full_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let stdout = child.stdout.take().ok_or_else(|| {
        std::io::Error::other("failed to capture ffmpeg stdout")
    })?;
    let stderr = child.stderr.take().ok_or_else(|| {
        std::io::Error::other("failed to capture ffmpeg stderr")
    })?;
    let (tx, rx) = channel::<f32>();
    let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_LINES)));

    let progress_handle = std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            match parse_progress_line(&line) {
                Some(("out_time_ms", v)) | Some(("out_time_us", v)) => {
                    if let Ok(us) = v.parse::<f64>() {
                        if tx.send(progress_fraction(us, duration_secs)).is_err() {
                            break;
                        }
                    }
                }
                Some(("progress", "end")) => {
                    let _ = tx.send(1.0);
                }
                _ => {}
            }
        }
    });

    let tail = Arc::clone(&stderr_tail);
    let stderr_handle = std::thread::spawn(move || {
        let mut reader = BufReader::new(stderr);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) => break,
                Ok(_) => {
                    let mut t = lock_recover(&tail);
                    if t.len() >= STDERR_TAIL_LINES {
                        t.pop_front();
                    }
                    t.push_back(line.trim_end().to_string());
                }
                Err(_) => break,
            }
        }
    });

    Ok(MonitoredChild {
        child,
        stderr_tail,
        progress_rx: rx,
        readers: vec![progress_handle, stderr_handle],
    })
}

impl MonitoredChild {
    pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    pub fn kill(&mut self) -> std::io::Result<()> {
        self.child.kill()
    }

    /// Drain pending progress updates; returns the latest fraction.
    pub fn poll_progress(&self) -> Option<f32> {
        self.progress_rx.try_iter().last()
    }

    /// Last stderr lines, oldest first.
    pub fn stderr_tail(&self) -> Vec<String> {
        lock_recover(&self.stderr_tail).iter().cloned().collect()
    }

    /// Wait for exit and join the reader threads. Returns the exit status
    /// and the stderr tail.
    pub fn finish(mut self) -> std::io::Result<(ExitStatus, Vec<String>)> {
        let status = self.child.wait()?;
        for handle in self.readers.drain(..) {
            let _ = handle.join();
        }
        let tail = self.stderr_tail();
        Ok((status, tail))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_progress_lines() {
        assert_eq!(
            parse_progress_line("out_time_ms=500000"),
            Some(("out_time_ms", "500000"))
        );
        assert_eq!(
            parse_progress_line("progress=end"),
            Some(("progress", "end"))
        );
        assert_eq!(parse_progress_line("no equals sign"), None);
        assert_eq!(parse_progress_line(""), None);
    }

    #[test]
    fn maps_time_to_fraction() {
        assert_eq!(progress_fraction(500_000.0, 1.0), 0.5);
        assert_eq!(progress_fraction(2_000_000.0, 1.0), 1.0); // clamped
        assert_eq!(progress_fraction(0.0, 2.0), 0.0);
        assert_eq!(progress_fraction(500_000.0, 0.0), 0.0); // unknown duration
    }
}
