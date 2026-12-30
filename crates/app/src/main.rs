// Release builds are pure GUI: no console window next to the app window.
// Debug builds keep the console so the --tools printer works in a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! FormatShift desktop app — Phase 6 GPUI view layer (spike).
//!
//! The view renders `formatshift_appmodel::AppModel` (the swappable-UI
//! seam, see docs/architecture.md): all state lives in the model, this
//! crate only draws it and forwards intent. Replacing GPUI means
//! replacing `ui/`, nothing else.
//!
//! Spike scope: three-pane layout (sidebar / tool grid / detail panel)
//! generated from the registry via the model, with working category
//! filtering and tool selection. Search text input, file picking and
//! job submission wiring are the next iterations.

mod ui;

use formatshift_appmodel::AppModel;
use gpui::{
    App, Bounds, Context, Render, TitlebarOptions, Window, WindowBounds, WindowOptions, div,
    prelude::*, px, size,
};

struct AppView {
    model: AppModel,
    /// UI-only palette state (issue #20 item 3); persistence lands with
    /// the interaction-contracts step.
    theme_mode: ui::theme::ThemeMode,
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = ui::theme::tokens(self.theme_mode);
        div()
            .relative()
            .size_full()
            .bg(t.bg)
            .text_color(t.text)
            .child(
                div()
                    .flex()
                    .size_full()
                    .child(self.render_sidebar(cx))
                    .child(self.render_center(cx))
                    .child(self.render_detail(cx)),
            )
            .children(self.render_runtime_dialog(cx))
    }
}

fn main() {
    // Phase 1 acceptance criterion stays available: print the full tool
    // tree generated from the registry.
    if std::env::args().any(|a| a == "--tools") {
        print_tool_tree();
        return;
    }

    gpui_platform::application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("FormatShift".into()),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| AppView {
                    model: AppModel::new(),
                    theme_mode: ui::theme::ThemeMode::default(),
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

/// Print the full tool tree generated from the registry (phase 1 debug
/// binary behavior, kept behind `--tools`).
fn print_tool_tree() {
    use formatshift_core::registry::{count_by_category, tools, tools_by_category};
    use formatshift_core::types::Category;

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
}
