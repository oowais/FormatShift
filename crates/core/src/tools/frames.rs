//! Video to frames: extract frames as numbered JPGs in a folder, or
//! assemble them into a single PDF (one frame per page).

use crate::engine::{run_ffmpeg_argv, EngineEvent};
use crate::error::{Error, Result};
use crate::ffmpeg::FfmpegBin;
use crate::tools::{convert, pdf};
use crate::types::{Job, OptionsExt};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

/// Run the video-to-frames tool. In folder mode `job.output` is the frames
/// directory (see `build_job`); in PDF mode it is the PDF file path.
pub fn run_frames_tool(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    bin: &FfmpegBin,
) -> Result<()> {
    let interval = job.options.choice("interval", "1");
    let kind = job.options.choice("output", "folder");

    if kind == "pdf" {
        let tmp = std::env::temp_dir().join(format!(
            "formatshift-frames-{}-{}",
            std::process::id(),
            job.id
        ));
        std::fs::create_dir_all(&tmp)?;
        let result = extract_and_assemble(job, cancel, event_tx, bin, &interval, &tmp);
        let _ = std::fs::remove_dir_all(&tmp);
        result
    } else {
        std::fs::create_dir_all(&job.output)?;
        extract(job, cancel, event_tx, bin, &interval, &job.output)?;
        Ok(())
    }
}

fn extract_and_assemble(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    bin: &FfmpegBin,
    interval: &str,
    tmp: &Path,
) -> Result<()> {
    extract(job, cancel, event_tx, bin, interval, tmp)?;
    let mut frames: Vec<_> = std::fs::read_dir(tmp)?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jpg"))
        .collect();
    frames.sort();
    if frames.is_empty() {
        return Err(Error::Decode("no frames were extracted".to_string()));
    }
    let mut entries = Vec::with_capacity(frames.len());
    for frame in &frames {
        if cancel.load(Ordering::SeqCst) {
            return Err(Error::Cancelled);
        }
        entries.push(convert::raster_entry(frame)?);
    }
    pdf::write_pdf(&entries, pdf::PageSize::Fit, &job.output)
}

/// Extract frames with FFmpeg into `out_dir` as frame-0001.jpg, ...
/// Returns the number of frames written.
fn extract(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
    bin: &FfmpegBin,
    interval: &str,
    out_dir: &Path,
) -> Result<usize> {
    let fps = match interval {
        "all" => None,
        "0.2" => Some("5"),
        "1" => Some("1"),
        "10" => Some("0.1"),
        other => {
            return Err(Error::InvalidOption(format!(
                "invalid frame interval: {other}"
            )))
        }
    };
    let pattern = out_dir.join("frame-%04d.jpg");
    let mut args: Vec<String> = vec![
        "-i".into(),
        job.input.to_string_lossy().to_string(),
    ];
    if let Some(fps) = fps {
        args.extend(["-vf".into(), format!("fps={fps}")]);
    }
    args.extend([
        "-q:v".into(),
        "3".into(),
        pattern.to_string_lossy().to_string(),
    ]);
    run_ffmpeg_argv(job, cancel, event_tx, bin, args)?;
    let count = std::fs::read_dir(out_dir)?
        .filter_map(|e| e.ok())
        .filter(|e| {
            e.path()
                .extension()
                .and_then(|e| e.to_str())
                == Some("jpg")
        })
        .count();
    if count == 0 {
        return Err(Error::Decode("no frames were extracted".to_string()));
    }
    Ok(count)
}
