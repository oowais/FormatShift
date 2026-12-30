// Release builds are pure GUI: no console window next to the app window.
// Debug builds keep the console so the --tools printer works in a terminal.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

//! FormatShift desktop app — Phase 6 GPUI view layer, hosted in GPUI
//! Kit's Root (issue #20 item 10).
//!
//! The view renders `formatshift_appmodel::AppModel` (the swappable-UI
//! seam, see docs/architecture.md): all state lives in the model, this
//! crate only draws it and forwards intent. Replacing GPUI means
//! replacing `ui/`, nothing else.
//!
//! The Kit facade re-exports the same gpui 0.3.0 runtime, so every
//! existing `gpui::` import in ui/ keeps working unchanged;
//! `gpui_kit::open_window` wraps AppView in Kit's Root, which hosts
//! dialogs, sheets and notifications.

mod ui;

use formatshift_appmodel::{AppModel, ThemePref};
use gpui::{
    App, Bounds, Context, FocusHandle, Render, TitlebarOptions, Window, WindowBounds, WindowOptions,
    prelude::*, px, size,
};

/// State of one convert-picker combobox (maintainer request: cascading
/// from→to dropdowns above the tool grid). UI-only state (issue #20
/// item 3); the text field is keystroke-driven (key_char), so no text
/// editing beyond append/backspace — format names are short ASCII.
pub(crate) struct ComboboxState {
    pub query: String,
    pub open: bool,
    pub highlight: usize,
    pub selected: Option<String>,
    pub handle: FocusHandle,
}

impl ComboboxState {
    fn new(handle: FocusHandle) -> Self {
        Self {
            query: String::new(),
            open: false,
            highlight: 0,
            selected: None,
            handle,
        }
    }
}

struct AppView {
    model: AppModel,
    /// UI-only palette state (issue #20 item 3); persistence lands with
    /// the interaction-contracts step.
    theme_mode: ui::theme::ThemeMode,
    /// UI-only sidebar state (issue #20 items 3/4): collapse toggle and
    /// keyboard navigation focus.
    sidebar_collapsed: bool,
    nav_focus: usize,
    nav_focus_visible: bool,
    nav_focus_handle: FocusHandle,
    /// UI-only panel state (issue #20 items 3/6): inspector width in px,
    /// drag-resized within 320–480 (default 400).
    inspector_width: f32,
    /// Convert picker comboboxes (from = input format, to = output).
    picker_from: ComboboxState,
    picker_to: ComboboxState,
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Layout lives in ui/shell.rs (issue #20 item 3); this crate root
        // keeps startup, window creation and the AppView state.
        self.render_shell(cx)
    }
}

impl AppView {
    /// Persist UI-only prefs (issue #20 item 7). Best-effort: a failed
    /// save only means prefs don't survive the restart.
    fn persist_ui_prefs(&self) {
        let prefs = formatshift_appmodel::UiPrefs {
            theme: match self.theme_mode {
                ui::theme::ThemeMode::Dark => ThemePref::Dark,
                ui::theme::ThemeMode::Light => ThemePref::Light,
            },
            sidebar_collapsed: self.sidebar_collapsed,
            inspector_width: self.inspector_width,
        };
        let _ = formatshift_appmodel::save_ui_prefs(&prefs);
    }
}

fn main() {
    // Phase 1 acceptance criterion stays available: print the full tool
    // tree generated from the registry.
    if std::env::args().any(|a| a == "--tools") {
        print_tool_tree();
        return;
    }

    // Issue #20 item 10: host the app in GPUI Kit's Root. Same gpui
    // 0.3.0 runtime throughout — only the entry point changes.
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    // Issue #20 item 1: minimum window 1024x700.
                    window_min_size: Some(size(px(1024.), px(700.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("FormatShift".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                cx,
                |_, cx| {
                    cx.new(|cx| {
                        // Issue #20 item 7: restore persisted UI prefs.
                        let prefs = formatshift_appmodel::load_ui_prefs();
                        AppView {
                            model: AppModel::new(),
                            theme_mode: match prefs.theme {
                                ThemePref::Dark => ui::theme::ThemeMode::Dark,
                                ThemePref::Light => ui::theme::ThemeMode::Light,
                            },
                            sidebar_collapsed: prefs.sidebar_collapsed,
                            nav_focus: 0,
                            nav_focus_visible: false,
                            nav_focus_handle: cx.focus_handle(),
                            inspector_width: prefs.inspector_width,
                            picker_from: ComboboxState::new(cx.focus_handle()),
                            picker_to: ComboboxState::new(cx.focus_handle()),
                        }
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
