//! Privacy cleaner and video-to-frames tests.
//!
//! Fixtures are hand-crafted: a minimal EXIF APP1 segment for JPEG, a tEXt
//! chunk for PNG, an EXIF RIFF chunk for WebP, and FFmpeg-written container
//! tags for MP4. Strip tests prove losslessness by byte-comparing the image
//! or stream data before and after.

use formatshift_core::engine::{Engine, EngineEvent, JobOutcome};
use formatshift_core::error::Error;
use formatshift_core::ffmpeg::FfmpegBin;
use formatshift_core::tools::metadata::{self, MetadataField};
use formatshift_core::types::{OptionValue, Options};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::OnceLock;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn opts(pairs: &[(&str, OptionValue)]) -> Options {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}

fn choice(v: &str) -> OptionValue {
    OptionValue::Choice(v.to_string())
}

// ---------------------------------------------------------------------------
// Fixture builders
// ---------------------------------------------------------------------------

/// Minimal little-endian TIFF/EXIF payload with Make and DateTime tags.
fn minimal_tiff() -> Vec<u8> {
    let mut t = Vec::new();
    t.extend_from_slice(b"II"); // little-endian
    t.extend_from_slice(&42u16.to_le_bytes());
    t.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset
                                              // IFD0: 2 entries
    t.extend_from_slice(&2u16.to_le_bytes());
    // Make (0x010F), ASCII, 8 bytes, value at offset 38
    t.extend_from_slice(&0x010Fu16.to_le_bytes());
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&8u32.to_le_bytes());
    t.extend_from_slice(&38u32.to_le_bytes());
    // DateTime (0x0132), ASCII, 20 bytes, value at offset 46
    t.extend_from_slice(&0x0132u16.to_le_bytes());
    t.extend_from_slice(&2u16.to_le_bytes());
    t.extend_from_slice(&20u32.to_le_bytes());
    t.extend_from_slice(&46u32.to_le_bytes());
    t.extend_from_slice(&0u32.to_le_bytes()); // no next IFD
                                              // Data area (offset 38 from TIFF start)
    debug_assert_eq!(t.len(), 38);
    t.extend_from_slice(b"TestCam\0");
    debug_assert_eq!(t.len(), 46);
    t.extend_from_slice(b"2026:01:01 10:00:00\0");
    t
}

/// Insert an EXIF APP1 segment right after the JPEG SOI marker.
fn jpeg_with_exif(jpeg: &[u8]) -> Vec<u8> {
    let mut payload = b"Exif\0\0".to_vec();
    payload.extend_from_slice(&minimal_tiff());
    let mut seg = vec![0xFF, 0xE1];
    seg.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    seg.extend_from_slice(&payload);

    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&seg);
    out.extend_from_slice(&jpeg[2..]);
    out
}

/// Insert a tEXt chunk before the PNG IEND chunk.
fn png_with_text(png: &[u8], keyword: &str, text: &str) -> Vec<u8> {
    let mut payload = keyword.as_bytes().to_vec();
    payload.push(0);
    payload.extend_from_slice(text.as_bytes());

    let mut chunk = Vec::new();
    chunk.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    chunk.extend_from_slice(b"tEXt");
    chunk.extend_from_slice(&payload);
    let mut crc = flate2::Crc::new();
    crc.update(b"tEXt");
    crc.update(&payload);
    chunk.extend_from_slice(&crc.sum().to_be_bytes());

    // IEND is the last 12 bytes (length 0 + type + CRC).
    let iend_pos = png.len() - 12;
    let mut out = png[..iend_pos].to_vec();
    out.extend_from_slice(&chunk);
    out.extend_from_slice(&png[iend_pos..]);
    out
}

/// Append an EXIF chunk to a WebP RIFF file and fix the RIFF size.
fn webp_with_exif(webp: &[u8]) -> Vec<u8> {
    let tiff = minimal_tiff();
    let mut chunk = Vec::new();
    chunk.extend_from_slice(b"EXIF");
    chunk.extend_from_slice(&(tiff.len() as u32).to_le_bytes());
    chunk.extend_from_slice(&tiff);
    if tiff.len() % 2 == 1 {
        chunk.push(0);
    }

    let mut out = webp.to_vec();
    out.extend_from_slice(&chunk);
    let riff_size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&riff_size.to_le_bytes());
    out
}

/// Bytes from the JPEG SOS marker to the end (entropy-coded image data).
fn jpeg_scan_data(jpeg: &[u8]) -> &[u8] {
    let pos = jpeg
        .windows(2)
        .position(|w| w == [0xFF, 0xDA])
        .expect("SOS marker");
    &jpeg[pos..]
}

/// Raw bytes of all PNG IDAT chunks, concatenated.
fn png_idat_data(png: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut pos = 8usize;
    while pos + 8 <= png.len() {
        let len = u32::from_be_bytes([png[pos], png[pos + 1], png[pos + 2], png[pos + 3]]) as usize;
        let kind = &png[pos + 4..pos + 8];
        if kind == b"IDAT" {
            out.extend_from_slice(&png[pos..pos + 12 + len]);
        }
        pos += 12 + len;
        if kind == b"IEND" {
            break;
        }
    }
    out
}

/// Raw bytes of the first VP8/VP8L chunk in a WebP file.
fn webp_image_chunk(webp: &[u8]) -> Vec<u8> {
    let mut pos = 12usize;
    while pos + 8 <= webp.len() {
        let fourcc = &webp[pos..pos + 4];
        let size = u32::from_le_bytes([webp[pos + 4], webp[pos + 5], webp[pos + 6], webp[pos + 7]])
            as usize;
        let total = 8 + size + (size % 2);
        if fourcc == b"VP8 " || fourcc == b"VP8L" {
            return webp[pos..pos + total].to_vec();
        }
        pos += total;
    }
    panic!("no VP8/VP8L chunk found");
}

// ---------------------------------------------------------------------------
// Shared sample context
// ---------------------------------------------------------------------------

struct Ctx {
    dir: PathBuf,
    bin: FfmpegBin,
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

    fn run_ffmpeg(&self, args: &[&str]) {
        let output = Command::new(&self.bin.ffmpeg)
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
    }

    fn probe_tags(&self, path: &Path) -> String {
        let output = Command::new(&self.bin.ffprobe)
            .args([
                "-v",
                "error",
                "-show_entries",
                "format_tags",
                "-of",
                "default=noprint_wrappers=1",
            ])
            .arg(path)
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).to_string()
    }

    /// MD5 of the copied video stream (proves stream data is unchanged).
    fn video_stream_md5(&self, path: &Path) -> String {
        let output = Command::new(&self.bin.ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-map", "0:v", "-c", "copy", "-f", "md5", "-"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

fn shared() -> &'static Ctx {
    static CTX: OnceLock<Ctx> = OnceLock::new();
    CTX.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("formatshift-privacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let bin = formatshift_core::runtime::resolve_any()
            .expect("FFmpeg required for privacy tests (set FORMATSHIFT_FFMPEG_DIR or install FFmpeg on PATH)")
            .bin;
        let ctx = Ctx { dir, bin };

        // Plain images.
        let img = image::RgbaImage::from_fn(32, 24, |x, y| {
            image::Rgba([(x * 8) as u8, (y * 10) as u8, 100, 255])
        });
        image::DynamicImage::ImageRgba8(img.clone())
            .save(ctx.path("plain.jpg"))
            .unwrap();
        image::DynamicImage::ImageRgba8(img.clone())
            .save(ctx.path("plain.png"))
            .unwrap();
        image::DynamicImage::ImageRgba8(img)
            .save(ctx.path("plain.webp"))
            .unwrap();

        // Video with container metadata, and a clean 1s/10fps clip.
        let tagged = ctx.path("tagged.mp4");
        let clean = ctx.path("clean.mp4");
        ctx.run_ffmpeg(&[
            "-f", "lavfi", "-i", "testsrc=duration=1:size=128x96:rate=10",
            "-f", "lavfi", "-i", "sine=frequency=440:duration=1",
            "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest",
            "-metadata", "title=SecretTitle",
            "-metadata", "comment=SecretComment",
            "-metadata", "creation_time=2026-01-01T00:00:00Z",
            tagged.to_str().unwrap(),
        ]);
        ctx.run_ffmpeg(&[
            "-f", "lavfi", "-i", "testsrc=duration=1:size=128x96:rate=10",
            "-c:v", "libx264", "-pix_fmt", "yuv420p",
            clean.to_str().unwrap(),
        ]);
        ctx
    })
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

fn no_cancel() -> std::sync::atomic::AtomicBool {
    std::sync::atomic::AtomicBool::new(false)
}

// ---------------------------------------------------------------------------
// JPEG
// ---------------------------------------------------------------------------

#[test]
fn jpeg_exif_inspect_and_lossless_strip() {
    let ctx = shared();
    let plain = std::fs::read(ctx.path("plain.jpg")).unwrap();
    let tagged = jpeg_with_exif(&plain);
    let input = ctx.path("exif.jpg");
    std::fs::write(&input, &tagged).unwrap();

    // Inspect finds the sensitive fields.
    let fields = metadata::inspect(&input, Some(&ctx.bin)).expect("inspect");
    let make = fields.iter().find(|f| f.key == "Make");
    assert!(make.is_some(), "Make field missing: {fields:?}");
    assert_eq!(make.unwrap().value, "TestCam");
    assert!(make.unwrap().sensitive, "Make must be flagged sensitive");
    assert!(
        fields
            .iter()
            .any(|f| f.key.contains("DateTime") && f.sensitive),
        "DateTime missing: {fields:?}"
    );

    // Strip is lossless: scan data byte-identical, pixels identical.
    let output = ctx.path("exif-stripped.jpg");
    let report = metadata::strip(&input, &output, &no_cancel()).expect("strip");
    assert!(
        report.removed.iter().any(|r| r.contains("EXIF")),
        "report: {report:?}"
    );
    let stripped = std::fs::read(&output).unwrap();
    assert!(
        !stripped.windows(6).any(|w| w == b"Exif\0\0"),
        "EXIF still present"
    );
    assert_eq!(
        jpeg_scan_data(&tagged),
        jpeg_scan_data(&stripped),
        "scan data must be byte-identical"
    );
    let a = image::open(&input).unwrap().to_rgba8();
    let b = image::open(&output).unwrap().to_rgba8();
    assert_eq!(a, b, "decoded pixels must be identical");

    // After stripping, inspection finds no sensitive fields.
    let after = metadata::inspect(&output, Some(&ctx.bin)).expect("inspect after");
    assert!(
        !after.iter().any(|f: &MetadataField| f.sensitive),
        "sensitive fields remain: {after:?}"
    );
}

// ---------------------------------------------------------------------------
// PNG
// ---------------------------------------------------------------------------

#[test]
fn png_text_inspect_and_lossless_strip() {
    let ctx = shared();
    let plain = std::fs::read(ctx.path("plain.png")).unwrap();
    let tagged = png_with_text(&plain, "Comment", "secret text");
    let input = ctx.path("text.png");
    std::fs::write(&input, &tagged).unwrap();

    let fields = metadata::inspect(&input, Some(&ctx.bin)).expect("inspect");
    assert!(
        fields
            .iter()
            .any(|f| f.key.contains("Comment") && f.value.contains("secret text")),
        "text chunk not found: {fields:?}"
    );

    let output = ctx.path("text-stripped.png");
    let report = metadata::strip(&input, &output, &no_cancel()).expect("strip");
    assert!(report.removed.iter().any(|r| r.contains("tEXt")));

    let stripped = std::fs::read(&output).unwrap();
    assert_eq!(
        png_idat_data(&tagged),
        png_idat_data(&stripped),
        "IDAT chunks must be byte-identical"
    );
    let a = image::open(&input).unwrap().to_rgba8();
    let b = image::open(&output).unwrap().to_rgba8();
    assert_eq!(a, b);
}

// ---------------------------------------------------------------------------
// WebP
// ---------------------------------------------------------------------------

#[test]
fn webp_exif_inspect_and_lossless_strip() {
    let ctx = shared();
    let plain = std::fs::read(ctx.path("plain.webp")).unwrap();
    let tagged = webp_with_exif(&plain);
    let input = ctx.path("exif.webp");
    std::fs::write(&input, &tagged).unwrap();

    let fields = metadata::inspect(&input, Some(&ctx.bin)).expect("inspect");
    assert!(
        fields
            .iter()
            .any(|f| f.key == "Make" && f.value == "TestCam"),
        "EXIF not found in WebP: {fields:?}"
    );

    let output = ctx.path("exif-stripped.webp");
    let report = metadata::strip(&input, &output, &no_cancel()).expect("strip");
    assert!(report.removed.iter().any(|r| r.contains("EXIF")));

    let stripped = std::fs::read(&output).unwrap();
    assert_eq!(
        webp_image_chunk(&tagged),
        webp_image_chunk(&stripped),
        "image chunk must be byte-identical"
    );
    let a = image::open(&input).unwrap().to_rgba8();
    let b = image::open(&output).unwrap().to_rgba8();
    assert_eq!(a, b, "decoded pixels must be identical");
}

// ---------------------------------------------------------------------------
// MP4
// ---------------------------------------------------------------------------

#[test]
fn mp4_tags_inspect_and_lossless_strip() {
    let ctx = shared();
    let input = ctx.path("tagged.mp4");

    let fields = metadata::inspect(&input, Some(&ctx.bin)).expect("inspect");
    assert!(
        fields
            .iter()
            .any(|f| f.key == "title" && f.value == "SecretTitle"),
        "title tag missing: {fields:?}"
    );
    assert!(
        fields.iter().any(|f| f.key == "comment" && f.sensitive),
        "comment tag missing: {fields:?}"
    );

    // Container formats strip through the engine's remux path.
    let output = run_tool(ctx, "privacy-cleaner", &input, Options::new()).expect("strip");

    let tags = ctx.probe_tags(&output);
    assert!(!tags.contains("SecretTitle"), "title still present: {tags}");
    assert!(
        !tags.contains("SecretComment"),
        "comment still present: {tags}"
    );
    assert_eq!(
        ctx.video_stream_md5(&input),
        ctx.video_stream_md5(&output),
        "video stream must be copied unchanged"
    );
}

// ---------------------------------------------------------------------------
// HEIC gap
// ---------------------------------------------------------------------------

#[test]
fn heic_strip_warns_instead_of_silently_failing() {
    let ctx = shared();
    // Any HEIC file will do; the strip must refuse with a readable warning
    // before touching the file.
    let fake = ctx.path("fake.heic");
    std::fs::write(&fake, b"not really heic").unwrap();
    let output = ctx.path("fake-out.heic");
    let err = metadata::strip(&fake, &output, &no_cancel()).expect_err("must refuse");
    assert!(
        err.to_string().contains("not supported"),
        "expected a clear warning, got: {err}"
    );
    assert!(!output.exists(), "no output may be written");
}

// ---------------------------------------------------------------------------
// Engine integration: privacy cleaner job
// ---------------------------------------------------------------------------

#[test]
fn privacy_cleaner_job_strips_and_preserves_original() {
    let ctx = shared();
    let plain = std::fs::read(ctx.path("plain.jpg")).unwrap();
    let input = ctx.path("job-exif.jpg");
    std::fs::write(&input, jpeg_with_exif(&plain)).unwrap();
    let before = std::fs::read(&input).unwrap();

    let out = run_tool(ctx, "privacy-cleaner", &input, Options::new()).expect("clean");
    assert!(out.is_file());
    let stripped = std::fs::read(&out).unwrap();
    assert!(!stripped.windows(6).any(|w| w == b"Exif\0\0"));
    assert_eq!(
        std::fs::read(&input).unwrap(),
        before,
        "original must be untouched"
    );
}

// ---------------------------------------------------------------------------
// Video to frames
// ---------------------------------------------------------------------------

#[test]
fn frames_folder_every_frame() {
    let ctx = shared();
    let options = opts(&[("interval", choice("all")), ("output", choice("folder"))]);
    let out = run_tool(ctx, "video-to-frames", &ctx.path("clean.mp4"), options).expect("frames");
    assert!(out.is_dir(), "folder mode output must be a directory");
    let count = std::fs::read_dir(&out).unwrap().count();
    assert_eq!(count, 10, "1s at 10fps must give 10 frames");
    let first = out.join("frame-0001.jpg");
    assert!(first.is_file());
    image::open(&first).expect("frame must be a valid JPEG");
}

#[test]
fn frames_folder_one_per_second() {
    let ctx = shared();
    let options = opts(&[("interval", choice("1")), ("output", choice("folder"))]);
    let out = run_tool(ctx, "video-to-frames", &ctx.path("clean.mp4"), options).expect("frames");
    let count = std::fs::read_dir(&out).unwrap().count();
    assert_eq!(count, 1, "1s clip at 1fps must give 1 frame");
}

#[test]
fn frames_single_pdf() {
    let ctx = shared();
    let options = opts(&[("interval", choice("all")), ("output", choice("pdf"))]);
    let out = run_tool(ctx, "video-to-frames", &ctx.path("clean.mp4"), options).expect("frames");
    assert_eq!(
        out.extension().and_then(|e| e.to_str()),
        Some("pdf"),
        "pdf mode output must be a .pdf"
    );
    let bytes = std::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("/Count 10"), "expected 10 pages: {text}");
}
