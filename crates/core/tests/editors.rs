//! Editor tests: argument builders for the video editor and audio cropper,
//! plus end-to-end runs of all three editors through the job engine.

use formatshift_core::engine::{Engine, EngineEvent, JobOutcome};
use formatshift_core::error::Error;
use formatshift_core::ffmpeg::{self, StreamInfo};
use formatshift_core::tools::editors::{build_audio_cropper_args, build_video_editor_args};
use formatshift_core::types::{AspectMode, OptionValue, Options};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn opts(pairs: &[(&str, OptionValue)]) -> Options {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn range(from: &str, to: &str) -> OptionValue {
    OptionValue::Range {
        from: from.to_string(),
        to: to.to_string(),
    }
}

fn aspect(ratio: &str, mode: AspectMode) -> OptionValue {
    OptionValue::Aspect {
        ratio: ratio.to_string(),
        mode,
    }
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> OptionValue {
    OptionValue::Rect { x, y, w, h }
}

fn info() -> StreamInfo {
    StreamInfo {
        streams: vec![
            ffmpeg::StreamCodec {
                codec_type: "video".to_string(),
                codec_name: "h264".to_string(),
            },
            ffmpeg::StreamCodec {
                codec_type: "audio".to_string(),
                codec_name: "aac".to_string(),
            },
        ],
        width: 128,
        height: 96,
        duration: 1.0,
        fps: 0.0,
    }
}

fn assert_pair(args: &[String], a: &str, b: &str) {
    assert!(
        args.windows(2).any(|w| w[0] == a && w[1] == b),
        "expected pair [{a}, {b}] in {args:?}"
    );
}

// ---------------------------------------------------------------------------
// Argument builder tests
// ---------------------------------------------------------------------------

#[test]
fn video_editor_defaults() {
    let args = build_video_editor_args(
        Path::new("in.mp4"),
        Path::new("out.mp4"),
        &Options::new(),
        &info(),
    )
    .unwrap();
    assert_pair(&args, "-c:v", "libx264");
    assert_pair(&args, "-c:a", "aac");
    assert_pair(&args, "-movflags", "+faststart");
    assert_pair(&args, "-map_metadata", "-1");
    assert_pair(&args, "-map", "0:v:0");
    assert_pair(&args, "-map", "0:a?");
    assert!(!args.iter().any(|a| a == "-vf"), "no filter by default");
    assert!(!args.iter().any(|a| a == "-an"), "audio kept by default");
}

#[test]
fn video_editor_trim_and_mute() {
    let options = opts(&[
        ("trim", range("0.5", "1.5")),
        ("mute", OptionValue::Bool(true)),
    ]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    assert_pair(&args, "-ss", "0.5");
    assert_pair(&args, "-to", "1.5");
    assert!(args.iter().any(|a| a == "-an"), "muted: {args:?}");
    assert!(
        !args.windows(2).any(|w| w[0] == "-c:a"),
        "no audio encode when muted"
    );
    assert!(
        !args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:a?"),
        "no audio map when muted: {args:?}"
    );
}

#[test]
fn video_editor_aspect_crop() {
    // 128x96 (4:3) → 16:9 crop: canvas 128x72.
    let options = opts(&[("aspect", aspect("16:9", AspectMode::Crop))]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    assert_pair(&args, "-vf", "crop=128:72");
    assert_pair(&args, "-map", "0:v:0");
    assert_pair(&args, "-map", "0:a?");
}

#[test]
fn video_editor_aspect_bars() {
    // 128x96 (4:3) → 9:16 bars: canvas 128x228.
    let options = opts(&[("aspect", aspect("9:16", AspectMode::Bars))]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    assert_pair(&args, "-vf", "pad=128:228:(ow-iw)/2:(oh-ih)/2:black");
    assert_pair(&args, "-map", "0:v:0");
    assert_pair(&args, "-map", "0:a?");
}

#[test]
fn video_editor_aspect_blur_uses_filter_complex() {
    // 128x96 → 1:1 blur: canvas 96x96.
    let options = opts(&[("aspect", aspect("1:1", AspectMode::Blur))]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    let graph = args
        .windows(2)
        .find(|w| w[0] == "-filter_complex")
        .map(|w| w[1].clone())
        .expect("filter_complex present");
    assert!(graph.contains("scale=96:96"), "{graph}");
    assert!(graph.contains("gblur"), "{graph}");
    assert!(graph.contains("overlay"), "{graph}");
    assert_pair(&args, "-map", "[v]");
    // Regression: the blurred-aspect mode must not silently drop audio.
    assert_pair(&args, "-map", "0:a?");
    assert_pair(&args, "-c:a", "aac");
}

#[test]
fn video_editor_crop_rect_applies_crop_filter() {
    // Manual crop rect: center half of the frame.
    let options = opts(&[("crop_rect", rect(0.25, 0.25, 0.5, 0.5))]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    assert_pair(&args, "-vf", "crop=iw*0.5:ih*0.5:iw*0.25:ih*0.25");
    assert_pair(&args, "-map", "0:v:0");
    assert_pair(&args, "-map", "0:a?");
}

#[test]
fn video_editor_crop_rect_full_frame_is_noop() {
    // Full-frame rect (the default) must not add a crop filter.
    let options = opts(&[("crop_rect", rect(0.0, 0.0, 1.0, 1.0))]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    assert!(
        !args.windows(2).any(|w| w[0] == "-vf"),
        "no -vf expected for full-frame crop rect, got {args:?}"
    );
}

#[test]
fn video_editor_crop_rect_overrides_aspect() {
    // When both are set, the manual crop rect wins over aspect-ratio crop.
    let options = opts(&[
        ("crop_rect", rect(0.1, 0.1, 0.8, 0.8)),
        ("aspect", aspect("16:9", AspectMode::Crop)),
    ]);
    let args =
        build_video_editor_args(Path::new("in.mp4"), Path::new("out.mp4"), &options, &info())
            .unwrap();
    assert_pair(&args, "-vf", "crop=iw*0.8:ih*0.8:iw*0.1:ih*0.1");
    // The aspect-ratio crop filter must NOT be present.
    assert!(
        !args.iter().any(|a| a == "crop=128:72"),
        "aspect crop should be skipped, got {args:?}"
    );
}

#[test]
fn video_editor_crop_rect_composes_with_resolution() {
    // Crop rect + resolution cap: scale is appended to the crop filter.
    // Use a tall input (2160px) so the 720p cap actually triggers a scale.
    let options = opts(&[
        ("crop_rect", rect(0.0, 0.0, 0.5, 0.5)),
        ("resolution", OptionValue::Choice("720p".to_string())),
    ]);
    let tall_info = StreamInfo {
        streams: info().streams.clone(),
        width: 128,
        height: 2160,
        duration: 1.0,
        fps: 0.0,
    };
    let args = build_video_editor_args(
        Path::new("in.mp4"),
        Path::new("out.mp4"),
        &options,
        &tall_info,
    )
    .unwrap();
    assert_pair(&args, "-vf", "crop=iw*0.5:ih*0.5:iw*0:ih*0,scale=-2:720");
}

#[test]
fn audio_cropper_segment_and_codec() {
    let options = opts(&[("segment", range("0.2", "0.8"))]);
    let args =
        build_audio_cropper_args(Path::new("in.wav"), Path::new("out.wav"), &options, &info())
            .unwrap();
    assert_pair(&args, "-ss", "0.2");
    assert_pair(&args, "-to", "0.8");
    assert_pair(&args, "-c:a", "pcm_s16le");

    let mp3 = build_audio_cropper_args(
        Path::new("in.wav"),
        Path::new("out.mp3"),
        &Options::new(),
        &info(),
    )
    .unwrap();
    assert_pair(&mp3, "-c:a", "libmp3lame");
}

#[test]
fn audio_cropper_fades() {
    // 1s file, segment 0.0-1.0 → fade duration 0.5s.
    let options = opts(&[
        ("fade_in", OptionValue::Bool(true)),
        ("fade_out", OptionValue::Bool(true)),
    ]);
    let args =
        build_audio_cropper_args(Path::new("in.wav"), Path::new("out.wav"), &options, &info())
            .unwrap();
    let af = args
        .windows(2)
        .find(|w| w[0] == "-af")
        .map(|w| w[1].clone())
        .expect("-af present");
    assert!(af.contains("afade=t=in:st=0:d=0.500"), "{af}");
    assert!(af.contains("afade=t=out:st=0.500:d=0.500"), "{af}");
}

// ---------------------------------------------------------------------------
// End-to-end tests through the engine
// ---------------------------------------------------------------------------

struct Ctx {
    dir: PathBuf,
    bin: ffmpeg::FfmpegBin,
}

impl Ctx {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn out_dir(&self) -> PathBuf {
        let dir = self
            .dir
            .join(format!("out-{}", COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn probe_dims(&self, path: &Path) -> (u32, u32) {
        let output = Command::new(&self.bin.ffprobe)
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height",
                "-of",
                "csv=p=0:s=x",
            ])
            .arg(path)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout);
        text.lines()
            .next()
            .and_then(|l| l.trim().split_once('x'))
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .unwrap_or((0, 0))
    }

    fn probe_codecs(&self, path: &Path) -> String {
        let output = Command::new(&self.bin.ffprobe)
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0",
            ])
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

fn shared() -> &'static Ctx {
    static CTX: std::sync::OnceLock<Ctx> = std::sync::OnceLock::new();
    CTX.get_or_init(setup)
}

fn setup() -> Ctx {
    let dir = std::env::temp_dir().join(format!("formatshift-editors-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let bin = formatshift_core::runtime::resolve_any()
        .expect("FFmpeg required for editor tests (set FORMATSHIFT_FFMPEG_DIR or install FFmpeg on PATH)")
        .bin;
    let ctx = Ctx { dir, bin };

    let run = |args: &[&str]| {
        let output = Command::new(&ctx.bin.ffmpeg)
            .arg("-y")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "ffmpeg {:?}: {}",
            args,
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let v = ctx.path("video.mp4");
    let a = ctx.path("audio.wav");
    run(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=1:size=128x96:rate=10",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1",
        "-c:v",
        "libx264",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
        v.to_str().unwrap(),
    ]);
    run(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=1",
        "-c:a",
        "pcm_s16le",
        a.to_str().unwrap(),
    ]);

    // MKV with an SRT subtitle stream (regression sample: default stream
    // selection would pull subrip subs into MP4 outputs and fail).
    let srt = ctx.path("subs.srt");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:00,500\nhello\n").unwrap();
    run(&[
        "-i",
        v.to_str().unwrap(),
        "-i",
        srt.to_str().unwrap(),
        "-map",
        "0:v",
        "-map",
        "0:a",
        "-map",
        "1",
        "-c:v",
        "copy",
        "-c:a",
        "copy",
        "-c:s",
        "srt",
        ctx.path("video_subs.mkv").to_str().unwrap(),
    ]);

    // 64x32 test image (2:1).
    let img = image::RgbaImage::from_fn(64, 32, |x, y| {
        image::Rgba([(x * 4) as u8, (y * 8) as u8, 200, 255])
    });
    img.save(ctx.path("wide.png")).unwrap();

    ctx
}

fn run_tool(ctx: &Ctx, tool_id: &str, input: &Path, options: Options) -> Result<PathBuf, Error> {
    let out_dir = ctx.out_dir();
    let (engine, events) = Engine::new(1);
    let job_id = engine.submit(tool_id, input, options, Some(&out_dir))?;
    let result = wait_for_job(&events, job_id);
    engine.shutdown();
    result
}

fn wait_for_job(events: &Receiver<EngineEvent>, job_id: u64) -> Result<PathBuf, Error> {
    loop {
        match events
            .recv_timeout(std::time::Duration::from_secs(120))
            .map_err(|e| Error::msg(format!("timed out waiting for job {job_id}: {e}")))?
        {
            EngineEvent::Finished {
                job_id: id,
                outcome,
            } if id == job_id => {
                return match outcome {
                    JobOutcome::Done(path) => Ok(path),
                    JobOutcome::Cancelled => Err(Error::Cancelled),
                    JobOutcome::Failed(e) => Err(e),
                };
            }
            _ => {}
        }
    }
}

#[test]
fn video_editor_trim_and_mute_end_to_end() {
    let ctx = shared();
    let options = opts(&[
        ("trim", range("0.2", "0.7")),
        ("mute", OptionValue::Bool(true)),
    ]);
    let out = run_tool(ctx, "video-editor", &ctx.path("video.mp4"), options).expect("edit");
    let duration = ffmpeg::probe_duration(&ctx.bin.ffprobe, &out).unwrap();
    assert!(
        (duration - 0.5).abs() < 0.2,
        "expected ~0.5s, got {duration}"
    );
    let codecs = ctx.probe_codecs(&out);
    assert!(!codecs.contains("aac"), "audio should be muted: {codecs}");
    assert!(codecs.contains("h264"), "video missing: {codecs}");
}

#[test]
fn video_editor_aspect_bars_end_to_end() {
    let ctx = shared();
    let options = opts(&[("aspect", aspect("9:16", AspectMode::Bars))]);
    let out = run_tool(ctx, "video-editor", &ctx.path("video.mp4"), options).expect("edit");
    let (w, h) = ctx.probe_dims(&out);
    let ratio = w as f64 / h as f64;
    assert!(
        (ratio - 9.0 / 16.0).abs() < 0.02,
        "expected 9:16, got {w}x{h}"
    );
}

#[test]
fn video_editor_aspect_crop_square_end_to_end() {
    let ctx = shared();
    let options = opts(&[("aspect", aspect("1:1", AspectMode::Crop))]);
    let out = run_tool(ctx, "video-editor", &ctx.path("video.mp4"), options).expect("edit");
    let (w, h) = ctx.probe_dims(&out);
    assert_eq!(w, h, "expected square output, got {w}x{h}");
}

#[test]
fn video_editor_aspect_blur_end_to_end() {
    let ctx = shared();
    let options = opts(&[("aspect", aspect("1:1", AspectMode::Blur))]);
    let out = run_tool(ctx, "video-editor", &ctx.path("video.mp4"), options).expect("edit");
    let (w, h) = ctx.probe_dims(&out);
    assert_eq!(w, h, "expected square output, got {w}x{h}");
    // Regression: blurred-aspect mode must keep the audio track.
    let codecs = ctx.probe_codecs(&out);
    assert!(
        codecs.contains("aac"),
        "blur mode dropped the audio: {codecs}"
    );
    assert!(codecs.contains("h264"), "video missing: {codecs}");
}

#[test]
fn video_editor_drops_subtitle_streams_end_to_end() {
    // An MKV with SRT subtitles must not fail the MP4 muxer: default
    // stream selection would pull the subrip stream into the output.
    let ctx = shared();
    let out = run_tool(
        ctx,
        "video-editor",
        &ctx.path("video_subs.mkv"),
        Options::new(),
    )
    .expect("edit");
    let codecs = ctx.probe_codecs(&out);
    assert!(codecs.contains("h264"), "video missing: {codecs}");
    assert!(codecs.contains("aac"), "audio missing: {codecs}");
    assert!(
        !codecs.contains("subrip") && !codecs.contains("srt"),
        "subtitles must not reach the MP4 output: {codecs}"
    );
}

#[test]
fn audio_cropper_segment_end_to_end() {
    let ctx = shared();
    let options = opts(&[("segment", range("0.2", "0.8"))]);
    let out = run_tool(ctx, "audio-cropper", &ctx.path("audio.wav"), options).expect("crop");
    let duration = ffmpeg::probe_duration(&ctx.bin.ffprobe, &out).unwrap();
    assert!(
        (duration - 0.6).abs() < 0.15,
        "expected ~0.6s, got {duration}"
    );
}

#[test]
fn audio_cropper_fades_end_to_end() {
    let ctx = shared();
    let options = opts(&[
        ("segment", range("0.2", "0.8")),
        ("fade_in", OptionValue::Bool(true)),
        ("fade_out", OptionValue::Bool(true)),
    ]);
    let out = run_tool(ctx, "audio-cropper", &ctx.path("audio.wav"), options).expect("crop");
    let duration = ffmpeg::probe_duration(&ctx.bin.ffprobe, &out).unwrap();
    assert!(
        (duration - 0.6).abs() < 0.15,
        "expected ~0.6s, got {duration}"
    );
}

#[test]
fn image_resizer_scale_percent() {
    let ctx = shared();
    let options = opts(&[("scale", OptionValue::Number(50.0))]);
    let out = run_tool(ctx, "image-resizer", &ctx.path("wide.png"), options).expect("resize");
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (32, 16));
}

#[test]
fn image_resizer_exact_width_keeps_aspect() {
    let ctx = shared();
    let options = opts(&[("width", OptionValue::Text("32".into()))]);
    let out = run_tool(ctx, "image-resizer", &ctx.path("wide.png"), options).expect("resize");
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (32, 16));
}

#[test]
fn image_resizer_aspect_crop_square() {
    let ctx = shared();
    let options = opts(&[("aspect", aspect("1:1", AspectMode::Crop))]);
    let out = run_tool(ctx, "image-resizer", &ctx.path("wide.png"), options).expect("resize");
    let img = image::open(&out).unwrap().to_rgba8();
    assert_eq!((img.width(), img.height()), (32, 32));
}

#[test]
fn image_resizer_aspect_bars_are_white() {
    let ctx = shared();
    // 64x32 (2:1) → 16:9 bars: canvas 64x36, image centered, white bars.
    let options = opts(&[("aspect", aspect("16:9", AspectMode::Bars))]);
    let out = run_tool(ctx, "image-resizer", &ctx.path("wide.png"), options).expect("resize");
    let img = image::open(&out).unwrap().to_rgba8();
    assert_eq!((img.width(), img.height()), (64, 36));
    let corner = img.get_pixel(0, 0);
    assert_eq!(corner.0, [255, 255, 255, 255], "bar should be white");
    let middle = img.get_pixel(32, 18);
    assert_ne!(
        middle.0,
        [255, 255, 255, 255],
        "center should be image content"
    );
}

#[test]
fn image_resizer_aspect_blur_end_to_end() {
    let ctx = shared();
    let options = opts(&[("aspect", aspect("1:1", AspectMode::Blur))]);
    let out = run_tool(ctx, "image-resizer", &ctx.path("wide.png"), options).expect("resize");
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (32, 32));
}

#[test]
fn image_resizer_upscale_option_is_wired() {
    // The AI upscale path itself is tested in tests/upscale.rs (it needs
    // the runtime binary + models). Here we only check the option is
    // accepted by the registry and reaches the resizer.
    let tool = formatshift_core::registry::find_tool("image-resizer").unwrap();
    assert!(
        tool.options.iter().any(|o| o.id() == "upscale"),
        "image-resizer must expose the upscale option"
    );
}

#[test]
fn resize_preview_png_scales_and_caps() {
    use formatshift_core::tools::editors::resize_preview_png;
    let ctx = shared();
    let input = ctx.path("wide.png"); // 64x32

    // Scale 50% with a generous cap: output is 32x16.
    let out = ctx.path("preview-50.png");
    let options = opts(&[("scale", OptionValue::Number(50.0))]);
    resize_preview_png(&input, &out, &options, 512).expect("preview");
    let img = image::open(&out).unwrap();
    assert_eq!((img.width(), img.height()), (32, 16));

    // Scale 400% with a tight cap: output is capped at max_dim on the
    // longest side, preserving aspect ratio.
    let out2 = ctx.path("preview-capped.png");
    let options = opts(&[("scale", OptionValue::Number(400.0))]);
    resize_preview_png(&input, &out2, &options, 100).expect("preview");
    let img = image::open(&out2).unwrap();
    // 400% of 64x32 = 256x128; capped to 100px longest side -> 100x50.
    assert_eq!((img.width(), img.height()), (100, 50));

    // Default options (no scale): output matches input dimensions.
    let out3 = ctx.path("preview-default.png");
    resize_preview_png(&input, &out3, &Options::new(), 512).expect("preview");
    let img = image::open(&out3).unwrap();
    assert_eq!((img.width(), img.height()), (64, 32));
}
