//! AI upscaler tests. These require the realesrgan-ncnn-vulkan binary
//! and model weights (via FORMATSHIFT_UPSCALER_DIR or the user runtime
//! dir); when either is missing the tests skip with an explicit message
//! (never silently).

use formatshift_core::engine::{Engine, EngineEvent, JobOutcome};
use formatshift_core::error::Error;
use formatshift_core::tools::upscale;
use formatshift_core::types::{OptionValue, Options};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;

/// Returns the models directory next to the discovered binary, if the
/// binary and the x4plus weights are both present.
fn upscaler_available() -> Option<PathBuf> {
    let bin = upscale::discover()?;
    let models = bin.parent()?.join("models");
    if models.join("realesrgan-x4plus.bin").is_file()
        && models.join("realesrgan-x4plus.param").is_file()
    {
        Some(models)
    } else {
        None
    }
}

macro_rules! skip_unless_upscaler {
    () => {
        if upscaler_available().is_none() {
            eprintln!(
                "SKIP: realesrgan-ncnn-vulkan binary or model weights not found \
                 (run binaries/fetch_binaries script)"
            );
            return;
        }
    };
}

/// Run an upscale, treating "no Vulkan device" as an explicit environment
/// skip (CI runners are GPU-less) rather than a failure. Real errors panic.
macro_rules! run_upscale_or_skip {
    ($input:expr, $output:expr, $scale:expr) => {
        match upscale::upscale(
            $input,
            $output,
            $scale,
            upscale::DEFAULT_MODEL,
            &AtomicBool::new(false),
            None,
        ) {
            Ok(_) => {}
            Err(Error::Unsupported(msg)) => {
                eprintln!("SKIP: upscaler cannot run in this environment: {msg}");
                return;
            }
            Err(e) => panic!("upscale failed: {e}"),
        }
    };
}

fn test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "formatshift-upscale-{}-{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn make_test_image(path: &Path, w: u32, h: u32) {
    let img = image::RgbaImage::from_fn(w, h, |x, y| {
        image::Rgba([(x * 7) as u8, (y * 11) as u8, ((x + y) * 3) as u8, 255])
    });
    img.save(path).unwrap();
}

#[test]
fn upscale_2x_doubles_dimensions() {
    skip_unless_upscaler!();
    let dir = test_dir("2x");
    let input = dir.join("in.png");
    let output = dir.join("out.png");
    make_test_image(&input, 32, 24);

    run_upscale_or_skip!(&input, &output, 2);

    let out = image::open(&output).expect("output decodes");
    assert_eq!((out.width(), out.height()), (64, 48), "2x dimensions");
}

#[test]
fn upscale_4x_quadruples_dimensions() {
    skip_unless_upscaler!();
    let dir = test_dir("4x");
    let input = dir.join("in.png");
    let output = dir.join("out.png");
    make_test_image(&input, 16, 16);

    run_upscale_or_skip!(&input, &output, 4);

    let out = image::open(&output).expect("output decodes");
    assert_eq!((out.width(), out.height()), (64, 64), "4x dimensions");
}

#[test]
fn upscale_output_is_plausible_not_noise() {
    skip_unless_upscaler!();
    let dir = test_dir("plausible");
    let input = dir.join("in.png");
    let output = dir.join("out.png");
    // Smooth gradient: a genuine model produces a smooth 2x version;
    // corrupt weights would produce noise.
    let img = image::RgbaImage::from_fn(32, 32, |x, _y| {
        image::Rgba([(x * 8) as u8, (x * 8) as u8, (x * 8) as u8, 255])
    });
    img.save(&input).unwrap();

    run_upscale_or_skip!(&input, &output, 2);

    let out = image::open(&output).unwrap().to_luma8();
    // Horizontal gradient must stay monotonic-ish: compare column means.
    let w = out.width();
    let column_mean = |x: u32| -> f64 {
        (0..out.height())
            .map(|y| out.get_pixel(x, y).0[0] as f64)
            .sum::<f64>()
            / out.height() as f64
    };
    let left = column_mean(w / 4);
    let right = column_mean(3 * w / 4);
    assert!(
        right > left + 20.0,
        "gradient should brighten left-to-right (left={left}, right={right})"
    );
}

#[test]
fn upscale_reports_progress_through_callback() {
    skip_unless_upscaler!();
    let dir = test_dir("progress");
    let input = dir.join("in.png");
    let output = dir.join("out.png");
    // Large enough to need several tiles, so multiple progress lines appear.
    make_test_image(&input, 512, 512);

    let fractions = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let collected = std::sync::Arc::clone(&fractions);
    let callback = move |f: f32| collected.lock().unwrap().push(f);

    match upscale::upscale(
        &input,
        &output,
        2,
        upscale::DEFAULT_MODEL,
        &AtomicBool::new(false),
        Some(&callback),
    ) {
        Ok(_) => {}
        Err(Error::Unsupported(msg)) => {
            eprintln!("SKIP: upscaler cannot run in this environment: {msg}");
            return;
        }
        Err(e) => panic!("upscale failed: {e}"),
    }

    let fractions = fractions.lock().unwrap();
    assert!(!fractions.is_empty(), "expected progress callbacks");
    assert_eq!(
        fractions.last().copied(),
        Some(1.0),
        "final callback must be 1.0"
    );
    for pair in fractions.windows(2) {
        assert!(
            pair[1] >= pair[0] - 1e-6,
            "progress must not go backwards: {fractions:?}"
        );
    }
}

#[test]
fn invalid_scale_is_rejected() {
    let dir = test_dir("badscale");
    let input = dir.join("in.png");
    let output = dir.join("out.png");
    make_test_image(&input, 8, 8);
    let err = upscale::upscale(
        &input,
        &output,
        3,
        upscale::DEFAULT_MODEL,
        &AtomicBool::new(false),
        None,
    )
    .expect_err("scale 3 must be rejected");
    assert!(
        err.to_string().contains("2x or 4x"),
        "unexpected error: {err}"
    );
}

#[test]
fn missing_binary_is_a_readable_error() {
    // Only meaningful when the binary is absent; otherwise this documents
    // the error path indirectly via the invalid-scale test above.
    if upscale::discover().is_some() {
        eprintln!("SKIP: upscaler binary present; absence path not exercisable");
        return;
    }
    let dir = test_dir("nobinary");
    let input = dir.join("in.png");
    let output = dir.join("out.png");
    make_test_image(&input, 8, 8);
    let err = upscale::upscale(
        &input,
        &output,
        2,
        upscale::DEFAULT_MODEL,
        &AtomicBool::new(false),
        None,
    )
    .expect_err("missing binary must error");
    assert!(
        err.to_string().contains("not found"),
        "unexpected error: {err}"
    );
}

// ---------------------------------------------------------------------------
// End-to-end through the engine (image resizer with AI upscale)
// ---------------------------------------------------------------------------

fn run_tool(
    tool_id: &str,
    input: &Path,
    options: Options,
    out_dir: &Path,
) -> Result<PathBuf, Error> {
    let (engine, events) = Engine::new(1);
    let job_id = engine.submit(tool_id, input, options, Some(out_dir))?;
    let result = wait_for_job(&events, job_id);
    engine.shutdown();
    result
}

fn wait_for_job(events: &Receiver<EngineEvent>, job_id: u64) -> Result<PathBuf, Error> {
    loop {
        match events
            .recv_timeout(std::time::Duration::from_secs(180))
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
fn image_resizer_with_ai_upscale_end_to_end() {
    skip_unless_upscaler!();
    let dir = test_dir("e2e");
    let input = dir.join("small.png");
    make_test_image(&input, 24, 18);
    let out_dir = dir.join("out");
    std::fs::create_dir_all(&out_dir).unwrap();

    let options: Options = [("upscale".to_string(), OptionValue::Choice("2x".to_string()))]
        .into_iter()
        .collect();

    let out = run_tool("image-resizer", &input, options, &out_dir);
    let out = match out {
        Ok(path) => path,
        Err(Error::Unsupported(msg)) => {
            eprintln!("SKIP: upscaler cannot run in this environment: {msg}");
            return;
        }
        Err(e) => panic!("resize+upscale failed: {e}"),
    };
    let img = image::open(&out).expect("output decodes");
    assert_eq!(
        (img.width(), img.height()),
        (48, 36),
        "24x18 at 2x must be 48x36"
    );
}
