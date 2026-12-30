//! FormatShift app entry point.
//!
//! Phase 1–5: console stub that prints the tool tree generated from the
//! registry. Phase 6 replaces this with the desktop UI.

use formatshift_core::registry::{count_by_category, tools, tools_by_category};
use formatshift_core::types::Category;

fn main() {
    let all = tools();
    println!("FormatShift — tool registry ({} tools)\n", all.len());
    for category in Category::ALL {
        let list = tools_by_category(category);
        println!(
            "{} ({})",
            category.label(),
            count_by_category(category)
        );
        for tool in list {
            println!(
                "  {:<16} {:<16} -> {:<6} {}",
                tool.title, tool.id, tool.output_format, tool.description
            );
        }
        println!();
    }
    debug_assert_eq!(all.len(), 53);
}
