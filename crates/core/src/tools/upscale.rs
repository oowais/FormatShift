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
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Default model (photorealistic, 4x base with 2x/3x/4x output scales).
pub const DEFAULT_MODEL: &str = "realesrgan-x4plus";

/// Anime-oriented model variant (name as accepted by the binary's -n flag).
pub const ANIME_MODEL: &str = "realesr-animevideov3";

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
pub fn upscale(
    input: &Path,
    output: &Path,
    scale: u32,
    model: &str,
    cancel: &AtomicBool,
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

    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(output);
            return Err(Error::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(Error::Internal(format!("upscaler wait failed: {e}"))),
        }
    }

    let output_result = child.wait_with_output()?;
    if output_result.status.success() && output.is_file() {
        return Ok(UpscaleReport::default());
    }

    let _ = std::fs::remove_file(output);
    let stderr = String::from_utf8_lossy(&output_result.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output_result.stdout).trim().to_string();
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
