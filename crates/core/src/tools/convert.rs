//! Format converters.
//!
//! * `ToolKind::Ffmpeg` (video/audio): pure argument builders, executed by
//!   the engine through the runtime FFmpeg binary. When the input's codecs
//!   fit the target container, the builder plans a stream copy (remux)
//!   instead of a re-encode — no generation loss.
//! * `ToolKind::Image`: Rust codecs (`image`, `resvg`, `psd` crates); HEIC,
//!   AVIF and lossy WebP go through the runtime FFmpeg binary, which keeps
//!   the app free of native library dependencies.
//! * `ToolKind::Document`: an original minimal PDF writer (image → PDF) and
//!   the pure-Rust `hayro` renderer (PDF → image).
//!
//! All functions return structured [`Error`]s and check the cancellation
//! flag between units of work.

use crate::error::{Error, Result};
use crate::ffmpeg::StreamInfo;
use crate::tools::pdf::{self, ImageEntry, ImageKind, PageSize};
use crate::types::{Category, Job, Options, OptionsExt, Tool};
use image::{ImageEncoder, RgbaImage};
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

// ---------------------------------------------------------------------------
// FFmpeg argument builders
// ---------------------------------------------------------------------------

/// Build the FFmpeg argument list for a `ToolKind::Ffmpeg` tool.
///
/// The returned args start at `-i` (global flags like `-y`/`-progress` are
/// prepended by the spawner) and end with the output path. When `streams`
/// is provided and the input codecs fit the target container, a stream-copy
/// (remux) plan is returned instead of a re-encode.
pub fn build_ffmpeg_args(
    tool: &Tool,
    input: &Path,
    output: &Path,
    options: &Options,
    streams: Option<&StreamInfo>,
) -> Result<Vec<String>> {
    let in_s = input.to_string_lossy().to_string();
    let out_s = output.to_string_lossy().to_string();

    if let Some(streams) = streams {
        if plan_remux(tool, streams) {
            return Ok(remux_args(tool, &in_s, &out_s));
        }
    }

    let mut args: Vec<String> = Vec::new();
    match tool.id {
        // -- Video → H.264 container (MP4/MOV/MKV) --------------------------
        "mov-to-mp4" | "mkv-to-mp4" | "avi-to-mp4" | "webm-to-mp4" | "wmv-to-mp4"
        | "flv-to-mp4" | "mpg-to-mp4" | "3gp-to-mp4" | "mp4-to-mov" | "mp4-to-mkv" => {
            args.extend([
                "-i".into(),
                in_s,
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "medium".into(),
                "-crf".into(),
                video_crf(options).into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                "192k".into(),
            ]);
            if tool.output_format == "mp4" || tool.output_format == "mov" {
                args.extend(["-movflags".into(), "+faststart".into()]);
            }
        }
        // -- MP4 → AVI (legacy-friendly MPEG-4 Part 2 + MP3) ----------------
        "mp4-to-avi" => {
            args.extend([
                "-i".into(),
                in_s,
                "-c:v".into(),
                "mpeg4".into(),
                "-q:v".into(),
                mpeg4_q(options).into(),
                "-c:a".into(),
                "libmp3lame".into(),
                "-q:a".into(),
                "4".into(),
            ]);
        }
        // -- MP4 → WEBM (VP9 + Opus) ----------------------------------------
        "mp4-to-webm" => {
            args.extend([
                "-i".into(),
                in_s,
                "-c:v".into(),
                "libvpx-vp9".into(),
                "-crf".into(),
                vp9_crf(options).into(),
                "-b:v".into(),
                "0".into(),
                "-row-mt".into(),
                "1".into(),
                "-deadline".into(),
                "good".into(),
                "-cpu-used".into(),
                "4".into(),
                "-c:a".into(),
                "libopus".into(),
                "-b:a".into(),
                "128k".into(),
            ]);
        }
        // -- GIF → MP4 -------------------------------------------------------
        "gif-to-mp4" => {
            args.extend([
                "-i".into(),
                in_s,
                "-an".into(),
                "-vf".into(),
                "scale=trunc(iw/2)*2:trunc(ih/2)*2".into(),
                "-c:v".into(),
                "libx264".into(),
                "-preset".into(),
                "medium".into(),
                "-crf".into(),
                "20".into(),
                "-pix_fmt".into(),
                "yuv420p".into(),
                "-movflags".into(),
                "+faststart".into(),
            ]);
        }
        // -- Video → GIF (palettegen/paletteuse) -----------------------------
        "mp4-to-gif" | "mov-to-gif" | "webm-to-gif" => {
            let width = options.choice("width", "480");
            let fps = options.choice("fps", "15");
            let mut vf = format!("fps={fps}");
            if width != "same" {
                vf.push_str(&format!(",scale={width}:-1:flags=lanczos"));
            }
            vf.push_str(",split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse");
            args.extend(["-i".into(), in_s]);
            if let Some((from, to)) = options.time_range("trim") {
                if !from.is_empty() {
                    args.extend(["-ss".into(), from]);
                }
                if !to.is_empty() {
                    args.extend(["-to".into(), to]);
                }
            }
            args.extend(["-vf".into(), vf, "-loop".into(), "0".into()]);
        }
        // -- Audio → MP3 ------------------------------------------------------
        "mp4-to-mp3" | "wav-to-mp3" | "m4a-to-mp3" | "flac-to-mp3" | "ogg-to-mp3"
        | "opus-to-mp3" | "wma-to-mp3" => {
            args.extend([
                "-i".into(),
                in_s,
                "-vn".into(),
                "-c:a".into(),
                "libmp3lame".into(),
                "-q:a".into(),
                mp3_q(options).into(),
            ]);
        }
        // -- Audio → WAV ------------------------------------------------------
        "mp3-to-wav" | "flac-to-wav" | "mp4-to-wav" => {
            args.extend([
                "-i".into(),
                in_s,
                "-vn".into(),
                "-c:a".into(),
                "pcm_s16le".into(),
            ]);
        }
        // -- WAV → FLAC -------------------------------------------------------
        "wav-to-flac" => {
            args.extend([
                "-i".into(),
                in_s,
                "-vn".into(),
                "-c:a".into(),
                "flac".into(),
            ]);
        }
        // -- MP3 → M4A (AAC) --------------------------------------------------
        "mp3-to-m4a" => {
            args.extend([
                "-i".into(),
                in_s,
                "-vn".into(),
                "-c:a".into(),
                "aac".into(),
                "-b:a".into(),
                aac_bitrate(options).into(),
            ]);
        }
        // -- MP3 → OGG (Vorbis) ----------------------------------------------
        "mp3-to-ogg" => {
            args.extend([
                "-i".into(),
                in_s,
                "-vn".into(),
                "-c:a".into(),
                "libvorbis".into(),
                "-q:a".into(),
                vorbis_q(options).into(),
            ]);
        }
        other => {
            return Err(Error::Unsupported(format!(
                "no FFmpeg argument builder for tool '{other}'"
            )))
        }
    }

    // Metadata policy: strip by default; keep basic tags for music files
    // (audio → audio conversions), strip everything coming out of a video
    // container.
    if input_is_video_container(tool) {
        args.extend(["-map_metadata".into(), "-1".into()]);
        // Never let default stream selection pull subtitle/data streams
        // into the output (e.g. SRT subs would fail the MP4 muxer).
        args.extend(["-sn".into(), "-dn".into()]);
    }

    args.push(out_s);
    Ok(args)
}

/// Decide whether a tool can stream-copy instead of re-encoding.
///
/// Only video container-to-container tools are considered; audio tools
/// always change codec, and `mp4-to-avi` deliberately re-encodes to legacy
/// codecs even when the input would fit the container.
///
/// Every stream the remux maps (all video + all audio) must fit the target
/// container. Subtitle/data/attachment streams are dropped explicitly by
/// the remux args (explicit maps + `-sn -dn`), so they never block a remux.
pub fn plan_remux(tool: &Tool, streams: &StreamInfo) -> bool {
    if tool.category != Category::Video || tool.id == "mp4-to-avi" {
        return false;
    }
    let mut saw_video = false;
    for stream in &streams.streams {
        let fits = match stream.codec_type.as_str() {
            "video" => {
                saw_video = true;
                video_codec_fits(tool.output_format, &stream.codec_name)
            }
            "audio" => audio_codec_fits(tool.output_format, &stream.codec_name),
            _ => true,
        };
        if !fits {
            return false;
        }
    }
    saw_video
}

fn video_codec_fits(output_format: &str, codec: &str) -> bool {
    match output_format {
        "mp4" | "mov" => matches!(codec, "h264" | "hevc" | "mpeg4"),
        "mkv" => matches!(
            codec,
            "h264" | "hevc" | "vp8" | "vp9" | "av1" | "mpeg4" | "mpeg2video"
        ),
        "avi" => matches!(codec, "mpeg4" | "h264" | "mjpeg"),
        "webm" => matches!(codec, "vp8" | "vp9" | "av1"),
        _ => false,
    }
}

fn audio_codec_fits(output_format: &str, codec: &str) -> bool {
    match output_format {
        "mp4" | "mov" => matches!(codec, "aac" | "alac"),
        "mkv" => matches!(
            codec,
            "aac" | "mp3" | "opus" | "vorbis" | "flac" | "ac3" | "pcm_s16le"
        ),
        "avi" => matches!(codec, "mp3" | "pcm_s16le" | "ac3"),
        "webm" => matches!(codec, "opus" | "vorbis"),
        _ => false,
    }
}

/// Argument list for a stream copy: same codecs, new container.
fn remux_args(tool: &Tool, in_s: &str, out_s: &str) -> Vec<String> {
    // Explicit maps keep every video and audio stream and drop subtitle
    // and data streams: default selection would otherwise try to carry
    // e.g. subrip subtitles into an MP4 and fail the muxer.
    let mut args = vec![
        "-i".into(),
        in_s.to_string(),
        "-map".into(),
        "0:v?".into(),
        "-map".into(),
        "0:a?".into(),
        "-sn".into(),
        "-dn".into(),
        "-c".into(),
        "copy".into(),
    ];
    if tool.output_format == "mp4" || tool.output_format == "mov" {
        args.extend(["-movflags".into(), "+faststart".into()]);
    }
    if input_is_video_container(tool) {
        args.extend(["-map_metadata".into(), "-1".into()]);
    }
    args.push(out_s.to_string());
    args
}

fn input_is_video_container(tool: &Tool) -> bool {
    const VIDEO_EXTS: &[&str] = &[
        "mp4", "mov", "mkv", "webm", "avi", "wmv", "flv", "mpg", "mpeg", "3gp", "gif",
    ];
    tool.input_formats.iter().any(|f| VIDEO_EXTS.contains(f))
}

fn video_crf(options: &Options) -> &'static str {
    match options.choice("quality", "balanced").as_str() {
        "high" => "18",
        "small" => "28",
        _ => "23",
    }
}

fn vp9_crf(options: &Options) -> &'static str {
    match options.choice("quality", "balanced").as_str() {
        "high" => "24",
        "small" => "40",
        _ => "32",
    }
}

fn mpeg4_q(options: &Options) -> &'static str {
    match options.choice("quality", "balanced").as_str() {
        "high" => "2",
        "small" => "8",
        _ => "5",
    }
}

fn mp3_q(options: &Options) -> &'static str {
    match options.choice("quality", "balanced").as_str() {
        "best" => "0",
        "small" => "5",
        _ => "2",
    }
}

fn aac_bitrate(options: &Options) -> &'static str {
    match options.choice("quality", "balanced").as_str() {
        "best" => "256k",
        "small" => "128k",
        _ => "192k",
    }
}

fn vorbis_q(options: &Options) -> &'static str {
    match options.choice("quality", "balanced").as_str() {
        "best" => "7",
        "small" => "3",
        _ => "5",
    }
}

// ---------------------------------------------------------------------------
// Image converters (ToolKind::Image)
// ---------------------------------------------------------------------------

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn temp_path(ext: &str) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!("formatshift-{}-{n}.{ext}", std::process::id()))
}

fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::SeqCst) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

/// Run an image converter end to end, checking cancellation between the
/// decode and encode units of work.
pub fn run_image_tool(tool: &Tool, job: &Job, cancel: &AtomicBool) -> Result<()> {
    let options = &job.options;
    let svg_width = if tool.id == "svg-to-png" {
        match options.choice("size", "original").as_str() {
            "original" => None,
            s => s.parse::<u32>().ok(),
        }
    } else {
        None
    };
    check_cancel(cancel)?;
    let img = decode_image(&job.input, svg_width)?;
    check_cancel(cancel)?;
    let quality = options.number("quality", 90.0);
    match tool.output_format {
        "jpg" => encode_jpg(&img, &job.output, quality),
        "png" => encode_png(&img, &job.output),
        "webp" => encode_webp(&img, &job.output, quality),
        "ico" => encode_ico(&img, &job.output, &options.choice("sizes", "all")),
        other => Err(Error::Unsupported(format!(
            "unsupported image output format: {other}"
        ))),
    }
}

/// Decode any supported input to an RGBA image.
pub(crate) fn decode_image(input: &Path, svg_width: Option<u32>) -> Result<RgbaImage> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "svg" => decode_svg(input, svg_width),
        "psd" => decode_psd(input),
        // HEIC/AVIF containers are decoded by the FFmpeg runtime (HEIF
        // brands demux through mov; hevc/av1 decoders), keeping the app
        // free of native libs.
        "heic" | "heif" | "avif" => decode_via_ffmpeg(input),
        _ => image::ImageReader::open(input)
            .map_err(Error::Io)?
            .with_guessed_format()
            .map_err(|e| Error::Decode(format!("{}: {e}", input.display())))?
            .decode()
            .map(|img| img.to_rgba8())
            .map_err(|e| Error::Decode(format!("{}: {e}", input.display()))),
    }
}

fn decode_svg(input: &Path, target_width: Option<u32>) -> Result<RgbaImage> {
    let data = std::fs::read(input)?;
    let options = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_data(&data, &options, &resolvers)
        .map_err(|e| Error::Decode(format!("invalid SVG {}: {e}", input.display())))?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return Err(Error::Decode(format!(
            "SVG {} has no intrinsic size",
            input.display()
        )));
    }
    let scale = match target_width {
        Some(w) if w > 0 => w as f32 / size.width(),
        _ => 1.0,
    };
    let width = (size.width() * scale).ceil() as u32;
    let height = (size.height() * scale).ceil() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height).ok_or_else(|| {
        Error::Decode(format!("SVG {} is too large to rasterize", input.display()))
    })?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied RGBA; convert to straight alpha.
    demultiply(pixmap.take(), width, height)
}

fn decode_psd(input: &Path) -> Result<RgbaImage> {
    let data = std::fs::read(input)?;
    let psd = psd::Psd::from_bytes(&data)
        .map_err(|e| Error::Decode(format!("invalid PSD {}: {e}", input.display())))?;
    let (width, height) = (psd.width(), psd.height());
    RgbaImage::from_raw(width, height, psd.rgba()).ok_or_else(|| {
        Error::Decode(format!(
            "PSD {} has inconsistent dimensions",
            input.display()
        ))
    })
}

/// Decode via the FFmpeg runtime (HEIC/AVIF containers). HEIF brands demux
/// through the mov demuxer and decode with hevc/av1 (verified on the pinned
/// build) — see `runtime::required_caps` for the per-tool equivalents.
fn decode_via_ffmpeg(input: &Path) -> Result<RgbaImage> {
    let ext = input
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    let required: &[crate::runtime::Capability] = match ext.as_str() {
        "avif" => &[
            crate::runtime::Capability::Demuxer("mov"),
            crate::runtime::Capability::Decoder("av1"),
        ],
        _ => &[
            crate::runtime::Capability::Demuxer("mov"),
            crate::runtime::Capability::Decoder("hevc"),
        ],
    };
    let label: &'static str = if ext == "avif" {
        "<avif-decode>"
    } else {
        "<heic-decode>"
    };
    let rt = crate::runtime::resolve_with_caps(label, required)?;
    let bin = &rt.bin;
    let tmp = temp_path("png");
    let result = crate::ffmpeg::hidden_command(&bin.ffmpeg)
        .args(["-y", "-v", "error", "-i"])
        .arg(input)
        .arg(&tmp)
        .output();
    let output = match result {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(Error::Io(e));
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_file(&tmp);
        return Err(Error::Decode(format!(
            "FFmpeg cannot decode {}: {}",
            input.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    let decoded = image::open(&tmp).map(|img| img.to_rgba8());
    let _ = std::fs::remove_file(&tmp);
    decoded.map_err(|e| Error::Decode(format!("cannot read decoded image: {e}")))
}

/// Convert premultiplied RGBA bytes to straight alpha.
fn demultiply(data: Vec<u8>, width: u32, height: u32) -> Result<RgbaImage> {
    let mut out = Vec::with_capacity(data.len());
    for px in data.as_chunks::<4>().0 {
        let a = px[3] as u16;
        if a == 0 || a == 255 {
            out.extend_from_slice(px);
        } else {
            for &c in &px[..3] {
                out.push(((c as u16 * 255 + a / 2) / a).min(255) as u8);
            }
            out.push(px[3]);
        }
    }
    RgbaImage::from_raw(width, height, out)
        .ok_or_else(|| Error::Internal("demultiply produced inconsistent dimensions".into()))
}

/// Composite RGBA onto a white background (for formats without alpha).
fn flatten_on_white(img: &RgbaImage) -> image::RgbImage {
    image::RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y);
        let a = p[3] as u16;
        let channel = |v: u8| -> u8 { ((v as u16 * a + 255 * (255 - a)) / 255) as u8 };
        image::Rgb([channel(p[0]), channel(p[1]), channel(p[2])])
    })
}

pub(crate) fn encode_jpg(img: &RgbaImage, output: &Path, quality: f64) -> Result<()> {
    let q = quality.clamp(1.0, 100.0).round() as u8;
    let rgb = flatten_on_white(img);
    let file = std::fs::File::create(output)?;
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(BufWriter::new(file), q);
    encoder
        .write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| Error::Encode(format!("JPEG: {e}")))
}

pub(crate) fn encode_png(img: &RgbaImage, output: &Path) -> Result<()> {
    let file = std::fs::File::create(output)?;
    let encoder = image::codecs::png::PngEncoder::new(BufWriter::new(file));
    encoder
        .write_image(
            img.as_raw(),
            img.width(),
            img.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|e| Error::Encode(format!("PNG: {e}")))
}

/// Lossy WebP via the FFmpeg runtime (the `image` crate only encodes
/// lossless WebP).
pub(crate) fn encode_webp(img: &RgbaImage, output: &Path, quality: f64) -> Result<()> {
    let rt = crate::runtime::resolve_with_caps(
        "<webp-encode>",
        &[crate::runtime::Capability::Encoder("libwebp")],
    )?;
    let bin = &rt.bin;
    let tmp = temp_path("png");
    encode_png(img, &tmp)?;
    let q = quality.clamp(0.0, 100.0).round().to_string();
    let result = crate::ffmpeg::hidden_command(&bin.ffmpeg)
        .args(["-y", "-v", "error", "-i"])
        .arg(&tmp)
        .args(["-c:v", "libwebp", "-quality", &q])
        .arg(output)
        .output();
    let _ = std::fs::remove_file(&tmp);
    match result {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(Error::Encode(format!(
            "WebP: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        ))),
        Err(e) => Err(Error::Io(e)),
    }
}

/// Write a Windows icon file. Original implementation: ICO container with
/// PNG-compressed entries (Vista and later).
pub(crate) fn encode_ico(img: &RgbaImage, output: &Path, sizes: &str) -> Result<()> {
    let sizes: Vec<u32> = match sizes {
        "all" => vec![16, 32, 48, 64, 128, 256],
        s => vec![s
            .parse::<u32>()
            .map_err(|_| Error::InvalidOption(format!("invalid icon size: {s}")))?],
    };

    let mut entries: Vec<(u32, Vec<u8>)> = Vec::new();
    for &size in &sizes {
        let resized =
            image::imageops::resize(img, size, size, image::imageops::FilterType::Lanczos3);
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(
                resized.as_raw(),
                size,
                size,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| Error::Encode(format!("PNG for ICO: {e}")))?;
        entries.push((size, png));
    }

    let mut out: Vec<u8> = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // reserved
    out.extend_from_slice(&1u16.to_le_bytes()); // type: icon
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * entries.len() as u32;
    for (size, png) in &entries {
        let dim = if *size >= 256 { 0u8 } else { *size as u8 };
        out.push(dim); // width
        out.push(dim); // height
        out.push(0); // palette colors
        out.push(0); // reserved
        out.extend_from_slice(&1u16.to_le_bytes()); // planes
        out.extend_from_slice(&32u16.to_le_bytes()); // bits per pixel
        out.extend_from_slice(&(png.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in &entries {
        out.extend_from_slice(png);
    }
    std::fs::write(output, out)?;
    Ok(())
}

/// Encode an image to `output`, choosing the encoder from the file extension.
pub(crate) fn encode_image_by_ext(img: &RgbaImage, output: &Path, quality: f64) -> Result<()> {
    let ext = output
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => encode_jpg(img, output, quality),
        "png" => encode_png(img, output),
        "webp" => encode_webp(img, output, quality),
        "ico" => encode_ico(img, output, "all"),
        "bmp" | "tiff" | "tif" => image::DynamicImage::ImageRgba8(img.clone())
            .save(output)
            .map_err(|e| Error::Encode(format!("{ext}: {e}"))),
        other => Err(Error::Unsupported(format!(
            "unsupported image output format: {other}"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Document converters (ToolKind::Document)
// ---------------------------------------------------------------------------

/// Run a document converter end to end, checking cancellation between
/// pages.
pub fn run_document_tool(tool: &Tool, job: &Job, cancel: &AtomicBool) -> Result<()> {
    let options = &job.options;
    match tool.id {
        "jpg-to-pdf" | "png-to-pdf" | "heic-to-pdf" => {
            let page = match options.choice("page", "fit").as_str() {
                "a4" => PageSize::A4,
                "letter" => PageSize::Letter,
                _ => PageSize::Fit,
            };
            // A job can carry several images: they combine into one
            // multi-page PDF, one image per page, in input order.
            let mut entries = Vec::with_capacity(job.inputs.len());
            for input in &job.inputs {
                check_cancel(cancel)?;
                entries.push(if tool.id == "jpg-to-pdf" {
                    jpeg_entry(input)?
                } else {
                    raster_entry(input)?
                });
            }
            check_cancel(cancel)?;
            pdf::write_pdf(&entries, page, &job.output)
        }
        "pdf-to-jpg" | "pdf-to-png" => {
            let dpi = options.choice("dpi", "150").parse::<f32>().unwrap_or(150.0);
            render_pdf_pages(&job.input, &job.output, dpi, tool.output_format, cancel)
        }
        other => Err(Error::Unsupported(format!(
            "no document handler for tool '{other}'"
        ))),
    }
}

/// Embed an original JPEG into a PDF page (no re-encode).
fn jpeg_entry(input: &Path) -> Result<ImageEntry> {
    let data = std::fs::read(input)?;
    let (width, height, components) = pdf::jpeg_info(&data)
        .ok_or_else(|| Error::Decode(format!("{} is not a baseline JPEG", input.display())))?;
    let kind = match components {
        1 => ImageKind::JpegGray,
        3 => ImageKind::Jpeg,
        4 => {
            return Err(Error::Unsupported(format!(
                "{} is a CMYK JPEG, which cannot be embedded directly",
                input.display()
            )))
        }
        c => {
            return Err(Error::Decode(format!(
                "unsupported JPEG component count: {c}"
            )))
        }
    };
    Ok(ImageEntry {
        width,
        height,
        kind,
        data,
    })
}

/// Decode any raster image and prepare it for PDF embedding (Flate RGB).
pub(crate) fn raster_entry(input: &Path) -> Result<ImageEntry> {
    let img = decode_image(input, None)?;
    let rgb = flatten_on_white(&img);
    let (width, height) = (rgb.width(), rgb.height());
    use std::io::Write;
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(rgb.as_raw())?;
    let data = encoder.finish()?;
    Ok(ImageEntry {
        width,
        height,
        kind: ImageKind::RgbFlate,
        data,
    })
}

/// Render every PDF page to an image, checking cancellation between pages.
/// Page 1 goes to `output`; further pages are written as `<stem>-2.<ext>`,
/// `<stem>-3.<ext>`, ... alongside.
fn render_pdf_pages(
    input: &Path,
    output: &Path,
    dpi: f32,
    format: &str,
    cancel: &AtomicBool,
) -> Result<()> {
    let data = std::fs::read(input)?;
    let doc = hayro::hayro_syntax::Pdf::new(data)
        .map_err(|e| Error::Decode(format!("invalid PDF {}: {e}", input.display())))?;
    let scale = dpi / 72.0;
    let cache = hayro::RenderCache::new();
    let interpreter_settings = hayro::hayro_interpret::InterpreterSettings::default();
    let render_settings = hayro::RenderSettings::default();
    let pixmap_settings = hayro::PixmapSettings {
        x_scale: scale,
        y_scale: scale,
        ..Default::default()
    };

    let dir = output.parent().unwrap_or_else(|| Path::new("."));
    let stem = output
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("page");

    let mut count = 0usize;
    for (i, page) in doc.pages().iter().enumerate() {
        check_cancel(cancel)?;
        let pixmap = hayro::render(
            page,
            &cache,
            &interpreter_settings,
            &render_settings,
            &pixmap_settings,
        );
        let (width, height) = (pixmap.width() as u32, pixmap.height() as u32);
        // vello pixmaps are premultiplied RGBA8.
        let img = demultiply(pixmap.data_as_u8_slice().to_vec(), width, height)?;
        let path = if i == 0 {
            output.to_path_buf()
        } else {
            dir.join(format!("{stem}-{}.{format}", i + 1))
        };
        match format {
            "jpg" => encode_jpg(&img, &path, 90.0)?,
            "png" => encode_png(&img, &path)?,
            other => {
                return Err(Error::Unsupported(format!(
                    "unsupported PDF output format: {other}"
                )))
            }
        }
        count += 1;
    }
    if count == 0 {
        return Err(Error::Decode(format!("{} has no pages", input.display())));
    }
    Ok(())
}
