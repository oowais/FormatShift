//! FormatShift app entry point.
//!
//! Phase 1–5: console stub that prints the tool tree generated from the
//! registry plus the FFmpeg discovery status. Phase 6 replaces this with
//! the desktop UI.

use formatshift_core::engine::Engine;
use formatshift_core::registry::{count_by_category, tools, tools_by_category};
use formatshift_core::types::Category;

fn main() {
    let all = tools();
    println!("FormatShift — tool registry ({} tools)\n", all.len());
    for category in Category::ALL {
        let list = tools_by_category(category);
        println!("{} ({})", category.label(), count_by_category(category));
        for tool in list {
            println!(
                "  {:<16} {:<16} -> {:<6} {}",
                tool.title, tool.id, tool.output_format, tool.description
            );
        }
        println!();
    }

    let (engine, _events) = Engine::new(1);
    match engine.ffmpeg() {
        Some(bin) => {
            println!("FFmpeg: {}", bin.ffmpeg.display());
            println!("ffprobe: {}", bin.ffprobe.display());
        }
        None => println!("FFmpeg: not found (run binaries/fetch_binaries.sh)"),
    }
    engine.shutdown();

    debug_assert_eq!(all.len(), 53);
}
