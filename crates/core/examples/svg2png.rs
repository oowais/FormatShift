//! Dev utility: rasterize an SVG to a PNG (used for app/installer icons).
//!
//! Usage: cargo run -p formatshift-core --example svg2png -- <in.svg> <out.png> [size]

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("svg2png: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        return Err("usage: svg2png <in.svg> <out.png> [size]".to_string());
    }
    let input = Path::new(&args[0]);
    let output = Path::new(&args[1]);
    let target: u32 = args
        .get(2)
        .map(|s| s.parse::<u32>().map_err(|_| format!("invalid size: {s}")))
        .transpose()?
        .unwrap_or(256);

    let data = std::fs::read(input).map_err(|e| format!("read {}: {e}", input.display()))?;
    let options = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_data(&data, &options, &resolvers)
        .map_err(|e| format!("parse {}: {e}", input.display()))?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return Err(format!("{} has no intrinsic size", input.display()));
    }
    let scale = target as f32 / size.width();
    let width = (size.width() * scale).ceil() as u32;
    let height = (size.height() * scale).ceil() as u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "image too large to rasterize".to_string())?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied RGBA; convert to straight alpha.
    let rgba = demultiply(pixmap.take());
    let img = image::RgbaImage::from_raw(width, height, rgba)
        .ok_or_else(|| "inconsistent raster dimensions".to_string())?;
    img.save(output)
        .map_err(|e| format!("save {}: {e}", output.display()))?;
    println!("wrote {} ({width}x{height})", output.display());
    Ok(())
}

fn demultiply(mut data: Vec<u8>) -> Vec<u8> {
    for px in data.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        if a == 0 {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        } else if a != 255 {
            for c in &mut px[..3] {
                *c = ((*c as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    data
}
