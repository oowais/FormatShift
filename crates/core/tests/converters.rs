//! Integration tests: generate tiny sample files, run every one of the 48
//! format converters through the job engine, and verify the outputs.
//!
//! Requires FFmpeg (via FORMATSHIFT_FFMPEG_DIR, `binaries/fetch_binaries.sh`,
//! or on PATH).
//! Samples that cannot be generated on a given machine are skipped with a
//! message rather than failing the suite.

use formatshift_core::engine::{Engine, EngineEvent, JobOutcome};
use formatshift_core::error::Error;
use formatshift_core::registry::find_tool;
use formatshift_core::tools::convert;
use formatshift_core::types::Options;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::OnceLock;
use std::time::Duration;

static OUT_COUNTER: AtomicU64 = AtomicU64::new(0);

struct Ctx {
    dir: PathBuf,
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    available: HashSet<String>,
}

impl Ctx {
    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    fn has(&self, name: &str) -> bool {
        self.available.contains(name)
    }

    /// Run FFmpeg, asserting success. For mandatory samples.
    /// Arguments prefixed with `@` are resolved against the temp dir.
    fn run_ffmpeg(&self, args: &[&str]) {
        if !self.try_ffmpeg(args) {
            panic!("ffmpeg {args:?} failed");
        }
    }

    /// Run FFmpeg, returning whether it succeeded. For optional samples.
    /// Arguments prefixed with `@` are resolved against the temp dir.
    fn try_ffmpeg(&self, args: &[&str]) -> bool {
        let owned: Vec<String> = args
            .iter()
            .map(|a| match a.strip_prefix('@') {
                Some(name) => self.dir.join(name).to_string_lossy().to_string(),
                None => a.to_string(),
            })
            .collect();
        let output = Command::new(&self.ffmpeg)
            .args(&owned)
            .output()
            .expect("failed to run ffmpeg");
        if !output.status.success() {
            eprintln!(
                "sample generation failed (ffmpeg {:?}): {}",
                args,
                String::from_utf8_lossy(&output.stderr).trim()
            );
            return false;
        }
        true
    }

    fn probe_codecs(&self, path: &Path) -> String {
        let output = Command::new(&self.ffprobe)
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
            .expect("failed to run ffprobe");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }
}

fn shared() -> &'static Ctx {
    static CTX: OnceLock<Ctx> = OnceLock::new();
    CTX.get_or_init(setup)
}

fn setup() -> Ctx {
    let dir = std::env::temp_dir().join(format!("formatshift-it-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let bin = formatshift_core::runtime::resolve_any()
        .expect(
            "FFmpeg is required for integration tests \
             (set FORMATSHIFT_FFMPEG_DIR to a directory with ffmpeg+ffprobe, \
             run the binaries/fetch_binaries script, or install FFmpeg on PATH)",
        )
        .bin;
    let mut ctx = Ctx {
        dir,
        ffmpeg: bin.ffmpeg,
        ffprobe: bin.ffprobe,
        available: HashSet::new(),
    };
    ctx.generate_samples();
    ctx
}

impl Ctx {
    fn generate_samples(&mut self) {
        let d = self.dir.clone();
        let p = |name: &str| d.join(name);
        let mut available = HashSet::new();
        let mut ok = |name: &str, success: bool| {
            if success {
                available.insert(name.to_string());
            }
        };

        // -- Video ---------------------------------------------------------
        self.run_ffmpeg(&[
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
            "@video.mp4",
        ]);
        ok("video.mp4", true);

        for name in ["video.mov", "video.mkv", "video.avi", "video.flv"] {
            let success = self.try_ffmpeg(&["-i", "@video.mp4", "-c", "copy", &format!("@{name}")]);
            ok(name, success);
        }

        let success = self.try_ffmpeg(&[
            "-i",
            "@video.mp4",
            "-c:v",
            "libvpx-vp9",
            "-crf",
            "40",
            "-b:v",
            "0",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-row-mt",
            "1",
            "-c:a",
            "libopus",
            "@video.webm",
        ]);
        ok("video.webm", success);

        let success = self.try_ffmpeg(&[
            "-i",
            "@video.mp4",
            "-c:v",
            "wmv2",
            "-c:a",
            "wmav2",
            "@video.wmv",
        ]);
        ok("video.wmv", success);

        let success = self.try_ffmpeg(&[
            "-i",
            "@video.mp4",
            "-r",
            "25",
            "-c:v",
            "mpeg1video",
            "-c:a",
            "mp2",
            "@video.mpg",
        ]);
        ok("video.mpg", success);

        let success = self.try_ffmpeg(&[
            "-i",
            "@video.mp4",
            "-c:v",
            "h263",
            "-c:a",
            "aac",
            "@video.3gp",
        ]);
        ok("video.3gp", success);

        let success = self.try_ffmpeg(&[
            "-i",
            "@video.mp4",
            "-vf",
            "fps=10,scale=96:-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse",
            "-loop",
            "0",
            "@video.gif",
        ]);
        ok("video.gif", success);

        // -- Audio ---------------------------------------------------------
        for (name, codec_args) in [
            ("audio.wav", vec!["-c:a", "pcm_s16le"]),
            ("audio.mp3", vec!["-c:a", "libmp3lame", "-q:a", "4"]),
            ("audio.flac", vec!["-c:a", "flac"]),
            ("audio.m4a", vec!["-c:a", "aac"]),
            ("audio.ogg", vec!["-c:a", "libvorbis"]),
            ("audio.opus", vec!["-c:a", "libopus"]),
            ("audio.wma", vec!["-c:a", "wmav2"]),
        ] {
            let mut args = vec!["-f", "lavfi", "-i", "sine=frequency=440:duration=1"];
            args.extend(codec_args);
            let out_arg = format!("@{name}");
            args.push(&out_arg);
            let success = self.try_ffmpeg(&args);
            ok(name, success);
        }

        // -- Images (image crate) -------------------------------------------
        let img = gradient_image(64, 64);
        for name in [
            "image.png",
            "image.jpg",
            "image.bmp",
            "image.tiff",
            "image.ico",
            "image.webp",
        ] {
            let success = image::DynamicImage::ImageRgba8(img.clone())
                .save(p(name))
                .is_ok();
            ok(name, success);
        }

        // AVIF sample via the runtime FFmpeg (native HEIF muxer).
        let success = self.try_ffmpeg(&[
            "-i",
            "@image.png",
            "-c:v",
            "libaom-av1",
            "-cpu-used",
            "8",
            "@image.avif",
        ]);
        ok("image.avif", success);

        // HEIC sample via the pure-Rust heic-rs encoder (dev-dependency).
        let heic_ok = (|| -> Result<(), String> {
            let mut himg = heic_rs::Image::zeroed(
                32,
                32,
                heic_rs::PixelLayout::Rgb8,
                heic_rs::DEFAULT_MAX_PIXELS,
            )
            .map_err(|e| e.to_string())?;
            for (i, px) in himg.data.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                px[0] = (i % 256) as u8;
                px[1] = 100;
                px[2] = 200;
            }
            let bytes = heic_rs::encode(&himg, &heic_rs::EncodeOptions::lossy(90))
                .map_err(|e| e.to_string())?;
            std::fs::write(p("image.heic"), bytes).map_err(|e| e.to_string())?;
            Ok(())
        })();
        match heic_ok {
            Ok(()) => {
                ok("image.heic", true);
            }
            Err(e) => eprintln!("HEIC sample skipped: {e}"),
        }

        // SVG sample (hand-written).
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
<rect width="64" height="64" fill="#2563EB"/>
<circle cx="32" cy="32" r="20" fill="#FFFFFF"/>
</svg>"##;
        let success = std::fs::write(p("image.svg"), svg).is_ok();
        ok("image.svg", success);

        // Minimal PSD sample (hand-crafted: header + raw planar RGB data).
        let psd = minimal_psd(16, 16);
        let success =
            std::fs::write(p("image.psd"), &psd).is_ok() && psd::Psd::from_bytes(&psd).is_ok();
        ok("image.psd", success);

        // PDF fixture: produced by our own JPG → PDF converter.
        let tool = find_tool("jpg-to-pdf").unwrap();
        let job = formatshift_core::types::Job::new(
            0,
            "jpg-to-pdf",
            p("image.jpg"),
            p("doc.pdf"),
            Options::new(),
        );
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let success = convert::run_document_tool(tool, &job, &cancel).is_ok();
        ok("doc.pdf", success);

        self.available = available;
    }
}

fn gradient_image(w: u32, h: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([
            (x * 255 / w.max(1)) as u8,
            (y * 255 / h.max(1)) as u8,
            128,
            255,
        ])
    })
}

/// Hand-craft a minimal valid PSD: header, empty sections, raw planar RGB.
fn minimal_psd(w: u32, h: u32) -> Vec<u8> {
    let mut v = Vec::new();
    v.extend_from_slice(b"8BPS");
    v.extend_from_slice(&1u16.to_be_bytes()); // version
    v.extend_from_slice(&[0u8; 6]); // reserved
    v.extend_from_slice(&3u16.to_be_bytes()); // channels: RGB
    v.extend_from_slice(&h.to_be_bytes());
    v.extend_from_slice(&w.to_be_bytes());
    v.extend_from_slice(&8u16.to_be_bytes()); // depth
    v.extend_from_slice(&3u16.to_be_bytes()); // color mode: RGB
    v.extend_from_slice(&0u32.to_be_bytes()); // color mode data
    v.extend_from_slice(&0u32.to_be_bytes()); // image resources
    v.extend_from_slice(&0u32.to_be_bytes()); // layer and mask info
    v.extend_from_slice(&0u16.to_be_bytes()); // compression: raw
    for plane in 0..3u8 {
        for i in 0..(w * h) {
            let x = i % w;
            let y = i / w;
            v.push(match plane {
                0 => (x * 255 / w.max(1)) as u8,
                1 => (y * 255 / h.max(1)) as u8,
                _ => 128,
            });
        }
    }
    v
}

// ---------------------------------------------------------------------------
// Engine driver
// ---------------------------------------------------------------------------

fn run_tool(ctx: &Ctx, tool_id: &str, input: &Path, options: Options) -> Result<PathBuf, Error> {
    let out_dir = ctx.dir.join(format!(
        "out-{}-{}",
        std::process::id(),
        OUT_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&out_dir).map_err(Error::Io)?;
    let (engine, events) = Engine::new(2);
    let job_id = engine.submit(tool_id, input, options, Some(&out_dir))?;
    let result = wait_for_job(&events, job_id);
    engine.shutdown();
    result
}

fn wait_for_job(events: &Receiver<EngineEvent>, job_id: u64) -> Result<PathBuf, Error> {
    loop {
        match events
            .recv_timeout(Duration::from_secs(120))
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

// ---------------------------------------------------------------------------
// The 48 converters
// ---------------------------------------------------------------------------

enum Expect {
    /// ffprobe must report this codec among the output streams.
    Codec(&'static str),
    /// Output must start with these magic bytes.
    Magic(&'static [u8]),
    /// Output must decode with the image crate.
    Image,
    /// Output must be a PDF.
    Pdf,
}

struct Case {
    tool: &'static str,
    input: &'static str,
    out_ext: &'static str,
    expect: Expect,
}

const CASES: &[Case] = &[
    // Video (16)
    Case {
        tool: "mp4-to-gif",
        input: "video.mp4",
        out_ext: "gif",
        expect: Expect::Magic(b"GIF8"),
    },
    Case {
        tool: "mov-to-mp4",
        input: "video.mov",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "mp4-to-mov",
        input: "video.mp4",
        out_ext: "mov",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "mkv-to-mp4",
        input: "video.mkv",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "avi-to-mp4",
        input: "video.avi",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "webm-to-mp4",
        input: "video.webm",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "mp4-to-webm",
        input: "video.mp4",
        out_ext: "webm",
        expect: Expect::Codec("vp9"),
    },
    Case {
        tool: "gif-to-mp4",
        input: "video.gif",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "mov-to-gif",
        input: "video.mov",
        out_ext: "gif",
        expect: Expect::Magic(b"GIF8"),
    },
    Case {
        tool: "webm-to-gif",
        input: "video.webm",
        out_ext: "gif",
        expect: Expect::Magic(b"GIF8"),
    },
    Case {
        tool: "mp4-to-mkv",
        input: "video.mp4",
        out_ext: "mkv",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "mp4-to-avi",
        input: "video.mp4",
        out_ext: "avi",
        expect: Expect::Codec("mpeg4"),
    },
    Case {
        tool: "wmv-to-mp4",
        input: "video.wmv",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "flv-to-mp4",
        input: "video.flv",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "mpg-to-mp4",
        input: "video.mpg",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    Case {
        tool: "3gp-to-mp4",
        input: "video.3gp",
        out_ext: "mp4",
        expect: Expect::Codec("h264"),
    },
    // Audio (13)
    Case {
        tool: "mp4-to-mp3",
        input: "video.mp4",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "wav-to-mp3",
        input: "audio.wav",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "mp3-to-wav",
        input: "audio.mp3",
        out_ext: "wav",
        expect: Expect::Codec("pcm_s16le"),
    },
    Case {
        tool: "m4a-to-mp3",
        input: "audio.m4a",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "flac-to-mp3",
        input: "audio.flac",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "ogg-to-mp3",
        input: "audio.ogg",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "opus-to-mp3",
        input: "audio.opus",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "wma-to-mp3",
        input: "audio.wma",
        out_ext: "mp3",
        expect: Expect::Codec("mp3"),
    },
    Case {
        tool: "mp4-to-wav",
        input: "video.mp4",
        out_ext: "wav",
        expect: Expect::Codec("pcm_s16le"),
    },
    Case {
        tool: "wav-to-flac",
        input: "audio.wav",
        out_ext: "flac",
        expect: Expect::Codec("flac"),
    },
    Case {
        tool: "flac-to-wav",
        input: "audio.flac",
        out_ext: "wav",
        expect: Expect::Codec("pcm_s16le"),
    },
    Case {
        tool: "mp3-to-m4a",
        input: "audio.mp3",
        out_ext: "m4a",
        expect: Expect::Codec("aac"),
    },
    Case {
        tool: "mp3-to-ogg",
        input: "audio.mp3",
        out_ext: "ogg",
        expect: Expect::Codec("vorbis"),
    },
    // Image (14)
    Case {
        tool: "png-to-jpg",
        input: "image.png",
        out_ext: "jpg",
        expect: Expect::Image,
    },
    Case {
        tool: "jpg-to-png",
        input: "image.jpg",
        out_ext: "png",
        expect: Expect::Image,
    },
    Case {
        tool: "heic-to-jpg",
        input: "image.heic",
        out_ext: "jpg",
        expect: Expect::Image,
    },
    Case {
        tool: "webp-to-png",
        input: "image.webp",
        out_ext: "png",
        expect: Expect::Image,
    },
    Case {
        tool: "png-to-webp",
        input: "image.png",
        out_ext: "webp",
        expect: Expect::Image,
    },
    Case {
        tool: "svg-to-png",
        input: "image.svg",
        out_ext: "png",
        expect: Expect::Image,
    },
    Case {
        tool: "psd-to-png",
        input: "image.psd",
        out_ext: "png",
        expect: Expect::Image,
    },
    Case {
        tool: "png-to-ico",
        input: "image.png",
        out_ext: "ico",
        expect: Expect::Image,
    },
    Case {
        tool: "webp-to-jpg",
        input: "image.webp",
        out_ext: "jpg",
        expect: Expect::Image,
    },
    Case {
        tool: "jpg-to-webp",
        input: "image.jpg",
        out_ext: "webp",
        expect: Expect::Image,
    },
    Case {
        tool: "heic-to-png",
        input: "image.heic",
        out_ext: "png",
        expect: Expect::Image,
    },
    Case {
        tool: "avif-to-jpg",
        input: "image.avif",
        out_ext: "jpg",
        expect: Expect::Image,
    },
    Case {
        tool: "tiff-to-jpg",
        input: "image.tiff",
        out_ext: "jpg",
        expect: Expect::Image,
    },
    Case {
        tool: "bmp-to-png",
        input: "image.bmp",
        out_ext: "png",
        expect: Expect::Image,
    },
    // Documents (5)
    Case {
        tool: "jpg-to-pdf",
        input: "image.jpg",
        out_ext: "pdf",
        expect: Expect::Pdf,
    },
    Case {
        tool: "pdf-to-jpg",
        input: "doc.pdf",
        out_ext: "jpg",
        expect: Expect::Image,
    },
    Case {
        tool: "png-to-pdf",
        input: "image.png",
        out_ext: "pdf",
        expect: Expect::Pdf,
    },
    Case {
        tool: "heic-to-pdf",
        input: "image.heic",
        out_ext: "pdf",
        expect: Expect::Pdf,
    },
    Case {
        tool: "pdf-to-png",
        input: "doc.pdf",
        out_ext: "png",
        expect: Expect::Image,
    },
];

#[test]
fn case_table_covers_all_48_converters() {
    assert_eq!(CASES.len(), 48, "the spec defines 48 format converters");
    for case in CASES {
        let tool = find_tool(case.tool)
            .unwrap_or_else(|| panic!("unknown tool in case table: {}", case.tool));
        assert!(
            tool.input_formats
                .contains(&case.input.rsplit('.').next().unwrap()),
            "{}: input {} not accepted",
            case.tool,
            case.input
        );
    }
}

#[test]
fn all_48_converters_run_green() {
    let ctx = shared();
    let mut failures: Vec<String> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for case in CASES {
        if !ctx.has(case.input) {
            skipped.push(format!("{} (no {} sample)", case.tool, case.input));
            continue;
        }
        match run_tool(ctx, case.tool, &ctx.path(case.input), Options::new()) {
            Ok(out) => {
                if let Err(e) = verify(ctx, case, &out) {
                    failures.push(format!("{}: {}", case.tool, e));
                }
            }
            Err(e) => failures.push(format!("{}: {}", case.tool, e)),
        }
    }

    // Skipped samples are reported explicitly, never silently.
    eprintln!(
        "integration samples skipped: {} {}",
        skipped.len(),
        if skipped.is_empty() {
            String::new()
        } else {
            format!("-> {}", skipped.join(", "))
        }
    );
    assert!(
        failures.is_empty(),
        "{} converter(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

fn verify(ctx: &Ctx, case: &Case, out: &Path) -> Result<(), String> {
    if !out.is_file() {
        return Err(format!("output missing: {}", out.display()));
    }
    let size = std::fs::metadata(out).map_err(|e| e.to_string())?.len();
    if size == 0 {
        return Err("output is empty".to_string());
    }
    let ext = out.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext != case.out_ext {
        return Err(format!("expected .{}, got .{ext}", case.out_ext));
    }
    match &case.expect {
        Expect::Codec(codec) => {
            let codecs = ctx.probe_codecs(out);
            if !codecs.contains(codec) {
                return Err(format!("expected codec {codec}, ffprobe says: {codecs}"));
            }
        }
        Expect::Magic(magic) => {
            let bytes = std::fs::read(out).map_err(|e| e.to_string())?;
            if !bytes.starts_with(magic) {
                return Err(format!(
                    "bad magic bytes: {:?}",
                    &bytes[..bytes.len().min(8)]
                ));
            }
        }
        Expect::Image => {
            image::open(out).map_err(|e| format!("image decode failed: {e}"))?;
        }
        Expect::Pdf => {
            let bytes = std::fs::read(out).map_err(|e| e.to_string())?;
            if !bytes.starts_with(b"%PDF-") {
                return Err("not a PDF".to_string());
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Engine behavior
// ---------------------------------------------------------------------------

#[test]
fn progress_events_flow_during_conversion() {
    let ctx = shared();
    // A longer video so progress updates have time to arrive.
    let long = ctx.path("long.mp4");
    ctx.run_ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=8:size=640x360:rate=30",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        long.to_str().unwrap(),
    ]);

    let out_dir = ctx.path("out-progress");
    std::fs::create_dir_all(&out_dir).unwrap();
    let (engine, events) = Engine::new(1);
    let job_id = engine
        .submit("mp4-to-mkv", &long, Options::new(), Some(&out_dir))
        .expect("submit");

    let mut saw_progress = false;
    let outcome = loop {
        match events
            .recv_timeout(Duration::from_secs(120))
            .expect("timed out waiting for events")
        {
            EngineEvent::Progress {
                job_id: id,
                fraction,
            } if id == job_id => {
                assert!(
                    fraction > 0.0 && fraction <= 1.0,
                    "fraction in range: {fraction}"
                );
                saw_progress = true;
            }
            EngineEvent::Finished {
                job_id: id,
                outcome,
            } if id == job_id => break outcome,
            _ => {}
        }
    };
    engine.shutdown();

    assert!(
        matches!(outcome, JobOutcome::Done(_)),
        "job failed: {outcome:?}"
    );
    assert!(saw_progress, "expected at least one progress event");
}

#[test]
fn cancellation_kills_running_job_and_deletes_partial_output() {
    let ctx = shared();
    let long = ctx.path("long-cancel.mp4");
    ctx.run_ffmpeg(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc=duration=20:size=1280x720:rate=30",
        "-c:v",
        "libx264",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        long.to_str().unwrap(),
    ]);

    let out_dir = ctx.path("out-cancel");
    std::fs::create_dir_all(&out_dir).unwrap();
    let (engine, events) = Engine::new(1);
    // VP9 encoding of 20s 720p takes far longer than the cancel delay.
    let job_id = engine
        .submit("mp4-to-webm", &long, Options::new(), Some(&out_dir))
        .expect("submit");
    std::thread::sleep(Duration::from_millis(400));
    engine.cancel(job_id);

    let outcome = loop {
        match events
            .recv_timeout(Duration::from_secs(120))
            .expect("timed out waiting for events")
        {
            EngineEvent::Finished {
                job_id: id,
                outcome,
            } if id == job_id => break outcome,
            _ => {}
        }
    };
    engine.shutdown();

    assert!(
        matches!(outcome, JobOutcome::Cancelled),
        "expected Cancelled, got {outcome:?}"
    );
    let remaining = std::fs::read_dir(&out_dir).unwrap().count();
    assert_eq!(remaining, 0, "partial output must be deleted on cancel");
}

#[test]
fn originals_are_never_modified() {
    let ctx = shared();
    let input = ctx.path("video.mp4");
    let before = std::fs::read(&input).unwrap();
    let out = run_tool(ctx, "mp4-to-gif", &input, Options::new()).expect("conversion");
    assert!(out.is_file());
    let after = std::fs::read(&input).unwrap();
    assert_eq!(before, after, "input file was modified");
}

/// MD5 of the copied video stream, to prove remux vs re-encode.
fn video_stream_md5(ctx: &Ctx, path: &Path) -> String {
    let output = Command::new(&ctx.ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v", "-c", "copy", "-f", "md5", "-"])
        .output()
        .expect("run ffmpeg");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

#[test]
fn compatible_conversions_remux_without_reencoding() {
    let ctx = shared();
    // video.mov is a stream copy of video.mp4 (h264 + aac), so mov-to-mp4
    // must plan a remux: the video stream data stays byte-identical.
    let input = ctx.path("video.mov");
    let out = run_tool(ctx, "mov-to-mp4", &input, Options::new()).expect("conversion");
    assert_eq!(
        video_stream_md5(ctx, &input),
        video_stream_md5(ctx, &out),
        "remux must copy the video stream unchanged"
    );

    // webm-to-mp4 cannot remux (VP9 does not fit MP4): the stream is
    // re-encoded and therefore differs.
    let webm = ctx.path("video.webm");
    let out = run_tool(ctx, "webm-to-mp4", &webm, Options::new()).expect("conversion");
    assert_ne!(
        video_stream_md5(ctx, &webm),
        video_stream_md5(ctx, &out),
        "incompatible codecs must be re-encoded"
    );
}

#[test]
fn remux_with_subtitles_drops_subs_and_keeps_av() {
    let ctx = shared();
    // MKV with h264 + aac + subrip subtitles. The old bare `-c copy` remux
    // let default stream selection carry the subrip stream into the MP4,
    // where the muxer rejects it; the job failed outright.
    let srt = ctx.path("subs.srt");
    std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:00,500\nhello\n").unwrap();
    let mkv = ctx.path("video_subs.mkv");
    ctx.run_ffmpeg(&[
        "-y",
        "-i",
        "@video.mp4",
        "-i",
        "@subs.srt",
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
        "@video_subs.mkv",
    ]);

    let out = run_tool(ctx, "mkv-to-mp4", &mkv, Options::new()).expect("conversion");
    let codecs = ctx.probe_codecs(&out);
    assert!(codecs.contains("h264"), "video missing: {codecs}");
    assert!(codecs.contains("aac"), "audio missing: {codecs}");
    assert!(
        !codecs.contains("subrip"),
        "subtitles must be dropped, not muxed into MP4: {codecs}"
    );
    // The fast path still applies: this was a remux, not a re-encode.
    assert_eq!(
        video_stream_md5(ctx, &mkv),
        video_stream_md5(ctx, &out),
        "expected a stream copy, got a re-encode"
    );
}

#[test]
fn image_to_pdf_combines_multiple_inputs_into_one_document() {
    let ctx = shared();
    // Three photos go in as ONE multi-input job and come out as a single
    // 3-page PDF — previously every job wrote a one-page PDF, so selecting
    // ten photos produced ten PDFs instead of one combined document.
    let inputs: Vec<PathBuf> = (0..3u32)
        .map(|i| {
            let path = ctx.path(&format!("multi-{i}.jpg"));
            image::DynamicImage::ImageRgba8(gradient_image(48 + i * 16, 32))
                .to_rgb8()
                .save(&path)
                .expect("save jpg");
            path
        })
        .collect();

    let out_dir = ctx.dir.join(format!(
        "out-{}-{}",
        std::process::id(),
        OUT_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&out_dir).unwrap();
    let (engine, events) = Engine::new(1);
    let job_id = engine
        .submit_multi("jpg-to-pdf", &inputs, Options::new(), Some(&out_dir))
        .expect("submit multi");
    let out = wait_for_job(&events, job_id).expect("combined pdf job");
    engine.shutdown();

    let data = std::fs::read(&out).expect("read pdf");
    let doc = hayro::hayro_syntax::Pdf::new(data).expect("valid PDF");
    assert_eq!(doc.pages().len(), 3, "one page per input image");

    // A single-input job still produces a one-page PDF.
    let out_dir2 = ctx.dir.join(format!(
        "out-{}-{}",
        std::process::id(),
        OUT_COUNTER.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::create_dir_all(&out_dir2).unwrap();
    let (engine2, events2) = Engine::new(1);
    let job_id2 = engine2
        .submit("jpg-to-pdf", &inputs[0], Options::new(), Some(&out_dir2))
        .expect("submit single");
    let out2 = wait_for_job(&events2, job_id2).expect("single pdf job");
    engine2.shutdown();
    let data2 = std::fs::read(&out2).expect("read pdf");
    let doc2 = hayro::hayro_syntax::Pdf::new(data2).expect("valid PDF");
    assert_eq!(doc2.pages().len(), 1, "single input stays one page");
}
