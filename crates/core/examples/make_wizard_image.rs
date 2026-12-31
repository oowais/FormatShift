//! Dev utility: render the app mark onto a branded gradient panel for the
//! Inno Setup wizard (WizardImageFile, modern style).
//!
//! Usage: cargo run -p formatshift-core --example make_wizard_image -- <in.svg> <out.png> [width] [height]

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("make_wizard_image: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 2 {
        return Err("usage: make_wizard_image <in.svg> <out.png> [width] [height]".to_string());
    }
    let input = Path::new(&args[0]);
    let output = Path::new(&args[1]);
    let width: u32 = args
        .get(2)
        .map(|s| s.parse::<u32>().map_err(|_| format!("invalid width: {s}")))
        .transpose()?
        .unwrap_or(480);
    let height: u32 = args
        .get(3)
        .map(|s| s.parse::<u32>().map_err(|_| format!("invalid height: {s}")))
        .transpose()?
        .unwrap_or(918);

    // Vertical brand gradient: blue #2563EB -> deep navy #172554.
    // Written directly into the pixmap (alpha 255, so premultiplied == straight).
    let top = (0x25u8, 0x63u8, 0xEBu8);
    let bottom = (0x17u8, 0x25u8, 0x54u8);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)
        .ok_or_else(|| "image too large".to_string())?;
    {
        let data = pixmap.data_mut();
        for (row, px) in data.chunks_exact_mut(width as usize * 4).enumerate() {
            let t = if height > 1 {
                row as f32 / (height - 1) as f32
            } else {
                0.0
            };
            let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
            let (r, g, b) = (
                mix(top.0, bottom.0),
                mix(top.1, bottom.1),
                mix(top.2, bottom.2),
            );
            for p in px.as_chunks_mut::<4>().0 {
                p[0] = r;
                p[1] = g;
                p[2] = b;
                p[3] = 255;
            }
        }
    }

    let svg = std::fs::read(input).map_err(|e| format!("read {}: {e}", input.display()))?;
    let options = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_data(&svg, &options, &resolvers)
        .map_err(|e| format!("parse {}: {e}", input.display()))?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return Err(format!("{} has no intrinsic size", input.display()));
    }
    // Fit the mark into 78% of the panel width, centered.
    let scale = (width as f32 * 0.78) / size.width();
    let x = (width as f32 - size.width() * scale) / 2.0;
    let y = (height as f32 - size.height() * scale) / 2.0;
    let transform = resvg::tiny_skia::Transform::from_row(scale, 0.0, 0.0, scale, x, y);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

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
