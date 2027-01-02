//! FFmpeg spawning, probing and progress parsing.
//!
//! FFmpeg is driven as an external binary via `std::process::Command` — no
//! FFI bindings. Binary discovery (override dir, system PATH, per-user
//! runtime folder, per-tool capability checks) lives in `crate::runtime`.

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

/// CREATE_NO_WINDOW: a GUI-subsystem app spawning console children
/// (ffmpeg, ffprobe, realsrgan) would otherwise flash a console window
/// per invocation — the startup capability probe alone spawns six.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Build a Command for a helper binary that never shows a console
/// window on Windows. Output capture is unaffected — callers pipe
/// stdout/stderr either way.
pub fn hidden_command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Extract a single poster frame as a scaled-down PNG for the editor
/// workspace preview (phase B). Tries one second in (skips fade-in
/// black), falling back to the first frame for very short inputs.
pub fn poster_frame(bin: &FfmpegBin, input: &Path, out: &Path, at_secs: f64) -> Result<()> {
    for seek in [at_secs, 0.0] {
        let output = hidden_command(&bin.ffmpeg)
            .args(["-y", "-v", "error", "-ss", &format!("{seek:.3}"), "-i"])
            .arg(input)
            .args(["-frames:v", "1", "-vf", "scale=960:-2"])
            .arg(out)
            .output()?;
        if output.status.success() && out.is_file() {
            return Ok(());
        }
    }
    Err(Error::ProbeFailed(format!(
        "could not extract a poster frame from {}",
        input.display()
    )))
}

/// Extract a horizontal filmstrip PNG (phase C timeline): `frames`
/// equally-spaced thumbnails tiled into one strip image.
pub fn filmstrip_png(
    bin: &FfmpegBin,
    input: &Path,
    out: &Path,
    duration_secs: f64,
    frames: u32,
) -> Result<()> {
    if duration_secs <= 0.0 || frames == 0 {
        return Err(Error::ProbeFailed(
            "filmstrip needs a positive duration".into(),
        ));
    }
    let fps = frames as f64 / duration_secs;
    let filter = format!("fps={fps:.6},scale=160:-2,tile={frames}x1");
    let output = hidden_command(&bin.ffmpeg)
        .args(["-y", "-v", "error", "-i"])
        .arg(input)
        .args(["-vf", &filter, "-frames:v", "1"])
        .arg(out)
        .output()?;
    if output.status.success() && out.is_file() {
        Ok(())
    } else {
        Err(Error::FfmpegFailed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ))
    }
}

/// Normalized audio peak buckets (0.0–1.0) for waveform rendering.
/// Decodes to mono 4 kHz f32le on stdout — bounded to one hour so memory
/// stays reasonable (~57 MB worst case) — then buckets by max absolute
/// sample and normalizes against the loudest bucket.
pub fn audio_peaks(bin: &FfmpegBin, input: &Path, buckets: usize) -> Result<Vec<f32>> {
    if buckets == 0 {
        return Ok(Vec::new());
    }
    let output = hidden_command(&bin.ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(input)
        .args(["-ac", "1", "-ar", "4000", "-t", "3600", "-f", "f32le", "-"])
        .output()?;
    if !output.status.success() {
        return Err(Error::FfmpegFailed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    let pcm = output.stdout;
    let samples = pcm.len() / 4;
    if samples == 0 {
        return Ok(vec![0.0; buckets]);
    }
    let per_bucket = (samples / buckets).max(1);
    let mut peaks = vec![0f32; buckets];
    for (i, chunk) in pcm.as_chunks::<4>().0.iter().enumerate() {
        let sample = f32::from_le_bytes(*chunk).abs();
        let bucket = (i / per_bucket).min(buckets - 1);
        if sample > peaks[bucket] {
            peaks[bucket] = sample;
        }
    }
    let loudest = peaks.iter().copied().fold(0f32, f32::max);
    if loudest > 0.0 {
        for peak in &mut peaks {
            *peak /= loudest;
        }
    }
    Ok(peaks)
}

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
    /// Average frame rate of the first video stream (0.0 if unknown).
    pub fps: f64,
}

/// Recover a poisoned mutex guard: a panicking job must not take down
/// unrelated workers.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

// Find ffmpeg/ffprobe lives in `crate::runtime` (issue #17): override
// directory, system PATH, then the per-user runtime folder — never a
// bundled copy next to the executable.

/// Probe a media file's duration in seconds via ffprobe.
pub fn probe_duration(ffprobe: &Path, input: &Path) -> Result<f64> {
    let output = hidden_command(ffprobe)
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
    let output = hidden_command(ffprobe)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream=codec_type,codec_name,width,height,avg_frame_rate",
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
            "avg_frame_rate" if current_is_video && info.fps == 0.0 => {
                // ffprobe reports rational rates like "30000/1001".
                info.fps = value
                    .split_once('/')
                    .map(|(num, den)| {
                        let n: f64 = num.parse().unwrap_or(0.0);
                        let d: f64 = den.parse().unwrap_or(1.0);
                        if d > 0.0 {
                            n / d
                        } else {
                            0.0
                        }
                    })
                    .unwrap_or_else(|| value.parse().unwrap_or(0.0));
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

    let mut child = hidden_command(ffmpeg)
        .args(&full_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| std::io::Error::other("failed to capture ffmpeg stdout"))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| std::io::Error::other("failed to capture ffmpeg stderr"))?;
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

    /// Phase B: poster frame extraction against a real runtime (skipped
    /// when none is available). Generates a tiny test video first.
    #[test]
    fn poster_frame_extracts_png() {
        let Ok(rt) = crate::runtime::resolve_any() else {
            eprintln!("skipping: no FFmpeg runtime available");
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("formatshift-test-poster-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let video = dir.join("in.mp4");
        let poster = dir.join("poster.png");

        // 2-second test pattern video.
        let status = hidden_command(&rt.bin.ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=320x240:rate=10",
            ])
            .args(["-pix_fmt", "yuv420p"])
            .arg(&video)
            .output()
            .unwrap();
        assert!(status.status.success(), "test video generation failed");

        poster_frame(&rt.bin, &video, &poster, 1.0).expect("poster frame");
        let bytes = std::fs::read(&poster).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "poster must be a PNG");

        // Phase C: filmstrip tiles thumbnails into one strip PNG.
        let strip = dir.join("strip.png");
        filmstrip_png(&rt.bin, &video, &strip, 2.0, 4).expect("filmstrip");
        let bytes = std::fs::read(&strip).unwrap();
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "filmstrip must be a PNG");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Phase B: waveform peaks against a real runtime (skipped when none
    /// is available). A sine wave must produce non-zero normalized peaks.
    #[test]
    fn audio_peaks_normalizes_buckets() {
        let Ok(rt) = crate::runtime::resolve_any() else {
            eprintln!("skipping: no FFmpeg runtime available");
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("formatshift-test-peaks-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let audio = dir.join("tone.wav");

        let status = hidden_command(&rt.bin.ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2",
            ])
            .arg(&audio)
            .output()
            .unwrap();
        assert!(status.status.success(), "test tone generation failed");

        let peaks = audio_peaks(&rt.bin, &audio, 32).expect("peaks");
        assert_eq!(peaks.len(), 32);
        assert!(
            peaks.iter().all(|p| (0.0..=1.0).contains(p)),
            "normalized: {peaks:?}"
        );
        assert!(peaks.iter().any(|p| *p > 0.5), "sine must peak: {peaks:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
