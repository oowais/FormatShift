//! Editors: video editor, audio cropper, image resizer.
//!
//! The video editor and audio cropper build FFmpeg argument lists (executed
//! by the engine like any converter). The image resizer works directly on
//! pixels with the `image` crate. AI upscale is wired in during the upscaler
//! phase.

use crate::engine::EngineEvent;
use crate::error::{Error, Result};
use crate::ffmpeg::StreamInfo;
use crate::tools::convert;
use crate::types::{AspectMode, Job, Options, OptionsExt};
use image::RgbaImage;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;

// ---------------------------------------------------------------------------
// Video editor
// ---------------------------------------------------------------------------

/// Build FFmpeg args for the video editor: trim, mute, aspect ratio with
/// cropped / blurred-edges / black-bars modes.
pub fn build_video_editor_args(
    input: &Path,
    output: &Path,
    options: &Options,
    info: &StreamInfo,
) -> Result<Vec<String>> {
    let in_s = input.to_string_lossy().to_string();
    let out_s = output.to_string_lossy().to_string();
    let mut args: Vec<String> = vec!["-i".into(), in_s];

    // Trim (output seeking: frame-accurate).
    if let Some((from, to)) = options.time_range("trim") {
        if !from.is_empty() {
            args.extend(["-ss".into(), from]);
        }
        if !to.is_empty() {
            args.extend(["-to".into(), to]);
        }
    }

    // Phase D: resolution cap — shrink-only scale composed into the
    // video filter chain (never upscales).
    let scale_vf = match options.choice("resolution", "same").as_str() {
        "1080p" => resolution_scale(info.height, 1080),
        "720p" => resolution_scale(info.height, 720),
        _ => None,
    };
    let mut vf_used = false;

    // Phase C2: free-form crop rectangle. When set (not full frame), it
    // overrides the aspect-ratio crop entirely — the user has manually
    // chosen the region of interest.
    let crop_rect = options.rect("crop_rect");
    let crop_active = matches!(
        crop_rect,
        Some((x, y, w, h)) if (x, y, w, h) != (0.0, 0.0, 1.0, 1.0)
    );
    if crop_active {
        if let Some((x, y, w, h)) = crop_rect {
            let x = x.clamp(0.0, 0.99);
            let y = y.clamp(0.0, 0.99);
            let w = w.clamp(0.01, 1.0 - x);
            let h = h.clamp(0.01, 1.0 - y);
            let mut vf = format!("crop=iw*{w}:ih*{h}:iw*{x}:ih*{y}");
            if let Some(scale) = &scale_vf {
                vf.push_str(&format!(",{scale}"));
            }
            args.extend(["-vf".into(), vf]);
            vf_used = true;
        }
    }

    // Aspect ratio — skipped when a manual crop rect is active.
    let mut filtered_video = false;
    if !crop_active {
        if let Some((ratio, mode)) = options.aspect("aspect") {
            if ratio != "original" {
                if info.width == 0 || info.height == 0 {
                    return Err(Error::InvalidInput(
                        "cannot determine input dimensions for aspect change".into(),
                    ));
                }
                let (rw, rh) = parse_ratio(&ratio)?;
                match mode {
                    AspectMode::Blur => {
                        let (cw, ch) = cover_canvas(info.width, info.height, rw, rh);
                        let tail = match &scale_vf {
                            Some(scale) => {
                                format!("overlay=(W-w)/2:(H-h)/2:eval=frame[vpre];[vpre]{scale}[v]")
                            }
                            None => "overlay=(W-w)/2:(H-h)/2:eval=frame[v]".to_string(),
                        };
                        let graph = format!(
                            "[0:v]split=2[bg][fg];\
                             [bg]scale={cw}:{ch}:force_original_aspect_ratio=increase,\
                             crop={cw}:{ch},gblur=sigma=30[bgblur];\
                             [fg]scale={cw}:{ch}:force_original_aspect_ratio=decrease[fgfit];\
                             [bgblur][fgfit]{tail}"
                        );
                        args.extend(["-filter_complex".into(), graph]);
                        filtered_video = true;
                    }
                    AspectMode::Crop => {
                        let (cw, ch) = cover_canvas(info.width, info.height, rw, rh);
                        let mut vf = format!("crop={cw}:{ch}");
                        if let Some(scale) = &scale_vf {
                            vf.push_str(&format!(",{scale}"));
                        }
                        args.extend(["-vf".into(), vf]);
                        vf_used = true;
                    }
                    AspectMode::Bars => {
                        let (cw, ch) = fit_canvas(info.width, info.height, rw, rh);
                        let mut vf = format!("pad={cw}:{ch}:(ow-iw)/2:(oh-ih)/2:black");
                        if let Some(scale) = &scale_vf {
                            vf.push_str(&format!(",{scale}"));
                        }
                        args.extend(["-vf".into(), vf]);
                        vf_used = true;
                    }
                }
            }
        }
    }

    // Resolution scale when no aspect filter consumed it.
    if !vf_used && !filtered_video {
        if let Some(scale) = &scale_vf {
            args.extend(["-vf".into(), scale.clone()]);
        }
    }

    // Explicit stream mapping. Once any -map is present FFmpeg disables
    // automatic selection for every stream type, so map exactly what the
    // output should contain: the (possibly filtered) video, the audio
    // unless muted, and never subtitle/data streams. Default selection
    // would otherwise pull e.g. SRT subtitles into an MP4 and fail the
    // muxer, and a filter_complex output would silently drop the audio.
    if filtered_video {
        args.extend(["-map".into(), "[v]".into()]);
    } else {
        args.extend(["-map".into(), "0:v:0".into()]);
    }

    // Audio.
    if options.flag("mute", false) {
        args.push("-an".into());
    } else {
        args.extend([
            "-map".into(),
            "0:a?".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "192k".into(),
        ]);
    }

    // Phase D: quality pills — the default keeps the previous encoding.
    let (preset, crf) = match options.choice("quality", "high").as_str() {
        "small" => ("veryfast", "30"),
        _ => ("medium", "23"),
    };
    args.extend([
        "-c:v".into(),
        "libx264".into(),
        "-preset".into(),
        preset.into(),
        "-crf".into(),
        crf.into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-movflags".into(),
        "+faststart".into(),
        "-map_metadata".into(),
        "-1".into(),
    ]);
    args.push(out_s);
    Ok(args)
}

/// Parse "16:9" into (16, 9).
fn parse_ratio(ratio: &str) -> Result<(u32, u32)> {
    let (w, h) = ratio
        .split_once(':')
        .ok_or_else(|| Error::InvalidOption(format!("invalid aspect ratio: {ratio}")))?;
    let w: u32 = w
        .parse()
        .map_err(|_| Error::InvalidOption(format!("invalid aspect ratio: {ratio}")))?;
    let h: u32 = h
        .parse()
        .map_err(|_| Error::InvalidOption(format!("invalid aspect ratio: {ratio}")))?;
    if w == 0 || h == 0 {
        return Err(Error::InvalidOption(format!(
            "invalid aspect ratio: {ratio}"
        )));
    }
    Ok((w, h))
}

fn even(v: u32) -> u32 {
    v.max(2) / 2 * 2
}

/// Shrink-only scale filter for the resolution cap; None when the input
/// is already at or below the cap (never upscales).
fn resolution_scale(input_height: u32, cap: u32) -> Option<String> {
    if input_height == 0 || input_height <= cap {
        return None;
    }
    Some(format!("scale=-2:{cap}"))
}

/// Canvas that covers the input at the target ratio (used for crop/blur).
fn cover_canvas(iw: u32, ih: u32, rw: u32, rh: u32) -> (u32, u32) {
    let input_aspect = iw as f64 / ih as f64;
    let target = rw as f64 / rh as f64;
    if input_aspect > target {
        (even((ih as f64 * target).round() as u32), even(ih))
    } else {
        (even(iw), even((iw as f64 / target).round() as u32))
    }
}

/// Canvas that contains the input at the target ratio (used for bars).
fn fit_canvas(iw: u32, ih: u32, rw: u32, rh: u32) -> (u32, u32) {
    let input_aspect = iw as f64 / ih as f64;
    let target = rw as f64 / rh as f64;
    if input_aspect > target {
        (even(iw), even((iw as f64 / target).round() as u32))
    } else {
        (even((ih as f64 * target).round() as u32), even(ih))
    }
}

// ---------------------------------------------------------------------------
// Audio cropper
// ---------------------------------------------------------------------------

/// Build FFmpeg args for the audio cropper: keep a segment, optional fades.
pub fn build_audio_cropper_args(
    input: &Path,
    output: &Path,
    options: &Options,
    info: &StreamInfo,
) -> Result<Vec<String>> {
    let in_s = input.to_string_lossy().to_string();
    let out_s = output.to_string_lossy().to_string();
    let mut args: Vec<String> = vec!["-i".into(), in_s];

    let (from, to) = options.time_range("segment").unwrap_or_default();
    let start: f64 = from.trim().parse().unwrap_or(0.0);
    let end: f64 = to.trim().parse().unwrap_or(info.duration);
    if !from.trim().is_empty() {
        args.extend(["-ss".into(), from.trim().to_string()]);
    }
    if !to.trim().is_empty() {
        args.extend(["-to".into(), to.trim().to_string()]);
    }

    let segment = (end - start).max(0.0);
    let fade_in = options.flag("fade_in", false);
    let fade_out = options.flag("fade_out", false);
    if fade_in || fade_out {
        if segment <= 0.0 {
            return Err(Error::InvalidOption(
                "cannot determine segment duration for fades".into(),
            ));
        }
        let d = segment.min(2.0) / 2.0;
        let mut filters: Vec<String> = Vec::new();
        if fade_in {
            filters.push(format!("afade=t=in:st=0:d={d:.3}"));
        }
        if fade_out {
            filters.push(format!("afade=t=out:st={:.3}:d={d:.3}", segment - d));
        }
        args.extend(["-af".into(), filters.join(",")]);
    }

    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    args.extend(audio_codec_args(&ext));
    // Music files keep their basic tags.
    args.push(out_s);
    Ok(args)
}

fn audio_codec_args(ext: &str) -> Vec<String> {
    let pairs: &[(&str, &str)] = match ext {
        "mp3" => &[("-c:a", "libmp3lame"), ("-q:a", "2")],
        "wav" => &[("-c:a", "pcm_s16le")],
        "flac" => &[("-c:a", "flac")],
        "m4a" => &[("-c:a", "aac"), ("-b:a", "192k")],
        "ogg" => &[("-c:a", "libvorbis"), ("-q:a", "5")],
        "opus" => &[("-c:a", "libopus"), ("-b:a", "128k")],
        "wma" => &[("-c:a", "wmav2")],
        _ => &[("-c:a", "aac")],
    };
    pairs
        .iter()
        .flat_map(|(a, b)| [a.to_string(), b.to_string()])
        .collect()
}

// ---------------------------------------------------------------------------
// Image resizer
// ---------------------------------------------------------------------------

/// Compute the target dimensions for the image resizer from the input
/// dimensions and options. Shared by the full pipeline and the live
/// preview so both always agree.
fn resize_target_dims(iw: u32, ih: u32, options: &Options) -> (u32, u32) {
    let keep = options.flag("keep_aspect", true);
    let width_req = options.choice("width", "").trim().parse::<u32>().ok();
    let height_req = options.choice("height", "").trim().parse::<u32>().ok();
    let scale = options.number("scale", 100.0) / 100.0;

    match (width_req, height_req) {
        (Some(w), Some(h)) if !keep => (w.max(1), h.max(1)),
        (Some(w), Some(h)) => fit_within(iw, ih, w, h),
        (Some(w), None) => {
            let s = w as f64 / iw as f64;
            (w.max(1), ((ih as f64 * s).round() as u32).max(1))
        }
        (None, Some(h)) => {
            let s = h as f64 / ih as f64;
            (((iw as f64 * s).round() as u32).max(1), h.max(1))
        }
        (None, None) => (
            ((iw as f64 * scale).round() as u32).max(1),
            ((ih as f64 * scale).round() as u32).max(1),
        ),
    }
}

/// Render a lightweight preview of the image resizer result to a PNG.
/// Used by the before/after compare slider in the editor workspace.
/// Caps the output at `max_dim` px on the longest side for fast
/// iteration; skips AI upscale (too slow for live preview). The preview
/// is visually proportional to the real output — same framing, same
/// aspect treatment, just smaller.
pub fn resize_preview_png(
    input: &Path,
    output: &Path,
    options: &Options,
    max_dim: u32,
) -> Result<()> {
    let img = convert::decode_image(input, None)?;
    let (iw, ih) = (img.width(), img.height());
    if iw == 0 || ih == 0 {
        return Err(Error::Decode("input image has zero dimensions".into()));
    }

    let (tw, th) = resize_target_dims(iw, ih, options);

    // Scale the target down to fit the preview cap.
    let cap = if tw.max(th) > max_dim {
        max_dim as f64 / tw.max(th) as f64
    } else {
        1.0
    };
    let pw = ((tw as f64 * cap).round() as u32).max(1);
    let ph = ((th as f64 * cap).round() as u32).max(1);

    // Downscale the source first when it is much larger than the
    // preview target — Lanczos on a huge image is slow and the extra
    // detail would be discarded anyway.
    let src_cap = (max_dim * 2).max(pw.max(ph));
    let working = if iw.max(ih) > src_cap {
        let s = src_cap as f64 / iw.max(ih) as f64;
        image::imageops::resize(
            &img,
            ((iw as f64 * s).round() as u32).max(1),
            ((ih as f64 * s).round() as u32).max(1),
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };

    let mut out = image::imageops::resize(&working, pw, ph, image::imageops::FilterType::Lanczos3);

    if let Some((ratio, mode)) = options.aspect("aspect") {
        if ratio != "original" {
            let (rw, rh) = parse_ratio(&ratio)?;
            out = apply_aspect(&out, rw, rh, mode);
        }
    }

    convert::encode_png(&out, output)
}

/// Run the image resizer: scale (percent or exact dimensions), aspect ratio
/// with cropped / blurred-edges / white-bars modes. Checks cancellation
/// between units of work. AI upscale progress is forwarded as engine
/// progress events.
pub fn run_image_resizer(
    job: &Job,
    cancel: &AtomicBool,
    event_tx: &Sender<EngineEvent>,
) -> Result<()> {
    let options = &job.options;
    let input = &job.input;
    let output = &job.output;
    let upscale = options.choice("upscale", "none");

    check_cancel(cancel)?;
    let img = convert::decode_image(input, None)?;
    let (iw, ih) = (img.width(), img.height());
    if iw == 0 || ih == 0 {
        return Err(Error::Decode("input image has zero dimensions".into()));
    }

    let (tw, th) = resize_target_dims(iw, ih, options);

    let mut out = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Lanczos3);
    check_cancel(cancel)?;

    if let Some((ratio, mode)) = options.aspect("aspect") {
        if ratio != "original" {
            let (rw, rh) = parse_ratio(&ratio)?;
            out = apply_aspect(&out, rw, rh, mode);
        }
    }
    check_cancel(cancel)?;

    // AI upscale (2x/4x) runs last, on the resized/framed image.
    if upscale != "none" {
        let scale: u32 = if upscale == "4x" { 4 } else { 2 };
        let job_id = job.id;
        let on_progress = |fraction: f32| {
            let _ = event_tx.send(EngineEvent::Progress { job_id, fraction });
        };
        out = apply_ai_upscale(&out, scale, cancel, Some(&on_progress))?;
    }
    check_cancel(cancel)?;

    convert::encode_image_by_ext(&out, output, options.number("quality", 90.0))
}

/// Run the realesrgan-ncnn-vulkan driver on an in-memory image via
/// temporary PNG files.
fn apply_ai_upscale(
    img: &RgbaImage,
    scale: u32,
    cancel: &AtomicBool,
    on_progress: Option<&dyn Fn(f32)>,
) -> Result<RgbaImage> {
    let tmp_in = convert::temp_path("png");
    let tmp_out = convert::temp_path("png");
    let result = (|| {
        convert::encode_png(img, &tmp_in)?;
        crate::tools::upscale::upscale(
            &tmp_in,
            &tmp_out,
            scale,
            crate::tools::upscale::DEFAULT_MODEL,
            cancel,
            on_progress,
        )?;
        image::open(&tmp_out)
            .map(|i| i.to_rgba8())
            .map_err(|e| Error::Decode(format!("upscaled image: {e}")))
    })();
    let _ = std::fs::remove_file(&tmp_in);
    let _ = std::fs::remove_file(&tmp_out);
    result
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::SeqCst) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Largest (w, h) with the input's aspect ratio that fits in (bw, bh).
fn fit_within(iw: u32, ih: u32, bw: u32, bh: u32) -> (u32, u32) {
    let s = (bw as f64 / iw as f64).min(bh as f64 / ih as f64);
    (
        ((iw as f64 * s).round() as u32).max(1),
        ((ih as f64 * s).round() as u32).max(1),
    )
}

fn apply_aspect(img: &RgbaImage, rw: u32, rh: u32, mode: AspectMode) -> RgbaImage {
    let (iw, ih) = (img.width(), img.height());
    let (cw, ch) = cover_canvas(iw, ih, rw, rh);
    match mode {
        AspectMode::Crop => {
            let x = (iw.saturating_sub(cw)) / 2;
            let y = (ih.saturating_sub(ch)) / 2;
            image::imageops::crop_imm(img, x, y, cw.min(iw), ch.min(ih)).to_image()
        }
        AspectMode::Bars => {
            let (fw, fh) = fit_canvas(iw, ih, rw, rh);
            let mut canvas = RgbaImage::from_pixel(fw, fh, image::Rgba([255, 255, 255, 255]));
            let (rw2, rh2) = fit_within(iw, ih, fw, fh);
            let resized =
                image::imageops::resize(img, rw2, rh2, image::imageops::FilterType::Lanczos3);
            let x = (fw - rw2) / 2;
            let y = (fh - rh2) / 2;
            image::imageops::overlay(&mut canvas, &resized, x.into(), y.into());
            canvas
        }
        AspectMode::Blur => {
            // Background: cover-scaled, center-cropped, blurred.
            let (bw, bh) = fit_within_cover(iw, ih, cw, ch);
            let bg_scaled =
                image::imageops::resize(img, bw, bh, image::imageops::FilterType::Lanczos3);
            let x = (bw.saturating_sub(cw)) / 2;
            let y = (bh.saturating_sub(ch)) / 2;
            let bg = image::imageops::crop_imm(&bg_scaled, x, y, cw.min(bw), ch.min(bh)).to_image();
            let bg = image::imageops::blur(&bg, 15.0);
            // Foreground: fit inside the canvas.
            let (fw, fh) = fit_within(iw, ih, cw, ch);
            let fg = image::imageops::resize(img, fw, fh, image::imageops::FilterType::Lanczos3);
            let mut canvas = bg;
            let x = (cw.saturating_sub(fw)) / 2;
            let y = (ch.saturating_sub(fh)) / 2;
            image::imageops::overlay(&mut canvas, &fg, x.into(), y.into());
            canvas
        }
    }
}

/// Smallest (w, h) with the input's aspect ratio that covers (cw, ch).
fn fit_within_cover(iw: u32, ih: u32, cw: u32, ch: u32) -> (u32, u32) {
    let s = (cw as f64 / iw as f64).max(ch as f64 / ih as f64);
    (
        ((iw as f64 * s).round() as u32).max(1),
        ((ih as f64 * s).round() as u32).max(1),
    )
}
