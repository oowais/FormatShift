//! AI upscaler: driver around the `realesrgan-ncnn-vulkan` binary.
//!
//! Runs fully offline on the GPU via Vulkan. The binary is bundled like
//! FFmpeg (see `binaries/`); discovery checks the bundled location first,
//! then PATH. The working directory is set to the binary's folder so the
//! bundled `models/` directory resolves.
//!
//! Note: this binary is Vulkan-only — there is no CPU mode. When no Vulkan
//! device is available the driver returns a readable error instead of
//! silently degrading (the spec's CPU-fallback idea is not implementable
//! with this binary; a CPU build could be added later).

use crate::error::{Error, Result};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

/// How many stderr lines are kept for error reporting.
const STDERR_TAIL_LINES: usize = 20;

/// Default model (photorealistic, 4x base with 2x/3x/4x output scales).
pub const DEFAULT_MODEL: &str = "realesrgan-x4plus";

/// Recover a poisoned mutex guard: a panicking reader thread must not take
/// down the job.
fn lock_recover<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Parse one progress line from the upscaler's stderr, e.g. "54,17%" or
/// "54.17%". The binary prints one line per completed tile, using the OS
/// locale's decimal separator (comma on de-DE, dot on en-US).
pub fn parse_progress_line(line: &str) -> Option<f32> {
    let number = line.trim().strip_suffix('%')?.replace(',', ".");
    let value: f64 = number.parse().ok()?;
    if !(0.0..=100.0).contains(&value) {
        return None;
    }
    Some((value / 100.0) as f32)
}

/// Result of an upscale run.
#[derive(Debug, Default)]
pub struct UpscaleReport {
    pub warnings: Vec<String>,
}

/// Find the realesrgan-ncnn-vulkan binary: bundled first, then PATH.
pub fn discover() -> Option<PathBuf> {
    for dir in bundled_dirs() {
        let candidate = exe_in(&dir, "realesrgan-ncnn-vulkan");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    find_on_path("realesrgan-ncnn-vulkan")
}

fn bundled_dirs() -> Vec<PathBuf> {
    // Walk up from the executable and the working directory (up to 8 levels
    // each) — Cargo's target layout depth varies across versions.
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

/// Upscale `input` by `scale` (2 or 4) into `output`.
///
/// The output format follows the output file extension (png/jpg/webp).
/// Checks `cancel` while the child runs; kills it on cancellation.
/// `on_progress` receives 0..=1 fractions parsed from the binary's
/// per-tile progress lines, plus a final 1.0 on success.
pub fn upscale(
    input: &Path,
    output: &Path,
    scale: u32,
    model: &str,
    cancel: &AtomicBool,
    on_progress: Option<&dyn Fn(f32)>,
) -> Result<UpscaleReport> {
    if scale != 2 && scale != 4 {
        return Err(Error::InvalidOption(format!(
            "AI upscale supports 2x or 4x, not {scale}x"
        )));
    }
    let binary = discover().ok_or_else(|| {
        Error::Unsupported(
            "AI upscaler not found. Run the binaries fetch script to install \
             realesrgan-ncnn-vulkan."
                .to_string(),
        )
    })?;

    if cancel.load(Ordering::SeqCst) {
        return Err(Error::Cancelled);
    }

    let work_dir = binary.parent().map(Path::to_path_buf);
    let mut command = Command::new(&binary);
    command
        .arg("-i")
        .arg(input)
        .arg("-o")
        .arg(output)
        .arg("-n")
        .arg(model)
        .arg("-s")
        .arg(scale.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = &work_dir {
        // The binary resolves models/ relative to the working directory.
        command.current_dir(dir);
    }
    let mut child = command
        .spawn()
        .map_err(|e| Error::Internal(format!("failed to start upscaler: {e}")))?;

    // Drain both pipes on dedicated reader threads. A child that fills the
    // OS pipe buffer blocks on write, which would deadlock a wait loop that
    // never reads; the stderr reader also parses per-tile progress lines.
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Internal("failed to capture upscaler stdout".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| Error::Internal("failed to capture upscaler stderr".into()))?;

    let stdout_buf = Arc::new(Mutex::new(Vec::new()));
    let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(STDERR_TAIL_LINES)));
    let (progress_tx, progress_rx) = channel::<f32>();

    let stdout_handle: JoinHandle<()> = {
        let buf = Arc::clone(&stdout_buf);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut chunk = [0u8; 8192];
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(n) => lock_recover(&buf).extend_from_slice(&chunk[..n]),
                    Err(_) => break,
                }
            }
        })
    };

    let stderr_handle: JoinHandle<()> = {
        let tail = Arc::clone(&stderr_tail);
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if let Some(fraction) = parse_progress_line(&line) {
                            if progress_tx.send(fraction).is_err() {
                                break;
                            }
                        }
                        let mut t = lock_recover(&tail);
                        if t.len() >= STDERR_TAIL_LINES {
                            t.pop_front();
                        }
                        t.push_back(line.trim_end().to_string());
                    }
                    Err(_) => break,
                }
            }
        })
    };

    let status = loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_handle.join();
            let _ = stderr_handle.join();
            let _ = std::fs::remove_file(output);
            return Err(Error::Cancelled);
        }
        if let Some(callback) = on_progress {
            if let Some(fraction) = progress_rx.try_iter().last() {
                callback(fraction);
            }
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(Error::Internal(format!("upscaler wait failed: {e}")));
            }
        }
    };

    let _ = stdout_handle.join();
    let _ = stderr_handle.join();

    if status.success() && output.is_file() {
        if let Some(callback) = on_progress {
            callback(1.0);
        }
        return Ok(UpscaleReport::default());
    }

    let _ = std::fs::remove_file(output);
    let stderr = lock_recover(&stderr_tail)
        .iter()
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let stdout = String::from_utf8_lossy(&lock_recover(&stdout_buf))
        .trim()
        .to_string();
    let detail = if stderr.is_empty() { stdout } else { stderr };
    let lower = detail.to_lowercase();
    if detail.is_empty()
        || lower.contains("vulkan")
        || lower.contains("device")
        || lower.contains("gpu")
        || lower.contains("shared librar")
    {
        // No output at all usually means the process could not initialize
        // (e.g. no Vulkan loader on a GPU-less machine).
        Err(Error::Unsupported(format!(
            "AI upscale needs a Vulkan-capable GPU, but none was usable here{}",
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        )))
    } else {
        Err(Error::Internal(format!("upscaler failed: {detail}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Option<f32>, b: f32) -> bool {
        a.is_some_and(|v| (v - b).abs() < 1e-5)
    }

    #[test]
    fn parses_locale_independent_progress_lines() {
        assert!(close(parse_progress_line("54,17%"), 0.5417));
        assert!(close(parse_progress_line("54.17%"), 0.5417));
        assert!(close(parse_progress_line("0,00%"), 0.0));
        assert!(close(parse_progress_line("100%"), 1.0));
        assert!(close(parse_progress_line(" 95,83% \r"), 0.9583));
    }

    #[test]
    fn rejects_non_progress_lines() {
        assert_eq!(
            parse_progress_line("[0 AMD Radeon RX 6700 XT]  queueC=1[4]"),
            None
        );
        assert_eq!(parse_progress_line("fp16-p/s/a=1/1/1"), None);
        assert_eq!(parse_progress_line(""), None);
        assert_eq!(parse_progress_line("150%"), None);
        assert_eq!(parse_progress_line("abc%"), None);
        assert_eq!(parse_progress_line("50 %"), None);
    }
}
