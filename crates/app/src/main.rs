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
//! All GPUI access goes through the Kit facade (issue #20 item 13):
//! `gpui_kit::*` re-exports the same gpui 0.3.0 runtime, and
//! `gpui_kit::open_window` wraps AppView in Kit's Root, which hosts
//! dialogs, sheets and notifications.

mod ui;
mod video_player;

#[cfg(windows)]
mod window_icon;

use formatshift_appmodel::{AppModel, ThemePref};
use formatshift_core::engine::{Engine, EngineEvent};
use gpui_kit::component::combobox::{ComboboxEvent, ComboboxState};
use gpui_kit::component::command::CommandState;
use gpui_kit::component::input::InputState;
use gpui_kit::component::resizable::ResizableState;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::slider::SliderState;
use gpui_kit::{
    prelude::*, px, size, App, Bounds, Context, Entity, FocusHandle, Render, TitlebarOptions,
    Window, WindowBounds, WindowOptions,
};
use std::collections::HashMap;
use std::sync::mpsc::Receiver;

/// Convert picker state (issue #20 item 12b): Kit Combobox over the
/// registry's format lists. UI-only state; the cascade and tool
/// selection live in the `AppView::new` subscriptions.
pub(crate) type PickerState = ComboboxState<SearchableVec<String>>;
pub(crate) type PickerEvent = ComboboxEvent<SearchableVec<String>>;

/// Phase C: which trim handle is being dragged on the workspace timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrimEdge {
    From,
    To,
}

/// Phase C2: which crop corner handle is being dragged on the poster frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CropCorner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

struct AppView {
    model: AppModel,
    /// UI-only palette state (issue #20 item 3); persistence lands with
    /// the interaction-contracts step.
    theme_mode: ui::theme::ThemeMode,
    /// UI-only sidebar state (issue #20 items 3/11): collapse toggle;
    /// keyboard navigation lives in Kit's SidebarMenu (item 11b).
    sidebar_collapsed: bool,
    /// UI-only panel state (issue #20 items 3/6): inspector width in px,
    /// drag-resized within 320–480 (default 400).
    inspector_width: f32,
    /// Issue #12: background update checks enabled (settings toggle).
    auto_check_updates: bool,
    /// Issue #12: update dialog + settings dialog open flags (UI-only).
    update_open: bool,
    settings_open: bool,
    /// Drop-zone drag-over highlight (post-#20 polish): set on drag-move
    /// over the input zone, cleared on exit, drop, or drag end.
    drop_hover: bool,
    /// Conversion engine + event channel (conversion-flow wiring); the
    /// view owns them, jobs are folded into the model by the poller in
    /// ui/convert.rs.
    engine: Engine,
    engine_events: Receiver<EngineEvent>,
    /// Shell split state (issue #20 item 11): Kit's ResizablePanelGroup
    /// owns the panel widths; AppView observes it to re-render on drags.
    shell_state: Entity<ResizableState>,
    /// Last expanded sidebar width, for Ctrl+B snap-back after a drag.
    sidebar_expanded_width: f32,
    /// Ctrl+K command palette (issue #20 item 12): interaction state and
    /// open flag are UI-only; Kit's CommandState owns query/selection.
    command_state: Entity<CommandState>,
    command_open: bool,
    /// Focus return target for when the palette closes.
    shell_focus: FocusHandle,
    /// Convert picker (issue #20 item 12b): Kit Combobox entities —
    /// from = input format, to = output valid for the from selection.
    picker_from: Entity<PickerState>,
    picker_to: Entity<PickerState>,
    /// Option editors (post-#20 polish): text inputs and sliders for the
    /// non-segmented option specs, built once per tool at startup.
    /// Input keys are "{tool_id}/{option_id}/{field}" (field = value,
    /// from, to); slider keys are "{tool_id}/{option_id}".
    option_inputs: HashMap<String, Entity<InputState>>,
    option_sliders: HashMap<String, Entity<SliderState>>,
    /// Issue #30: keyboard navigation. The tool grid is a single tab stop
    /// with a roving cursor; the output Change link and the Convert button
    /// are their own tab stops.
    grid_focus: FocusHandle,
    change_focus: FocusHandle,
    convert_focus: FocusHandle,
    grid_cursor: Option<usize>,
    grid_focused: bool,
    /// Phase B: editor media previews. `preview_poster` is a generated
    /// temp PNG for the staged video; `waveform_peaks` are normalized
    /// audio peaks. `preview_loaded_for` guards reloads per staged file —
    /// render only shows data whose loaded_for matches the current
    /// staging, so stale previews never display.
    preview_poster: Option<std::path::PathBuf>,
    waveform_peaks: Vec<f32>,
    preview_loaded_for: Option<std::path::PathBuf>,
    preview_loading: bool,
    preview_generation: u64,
    /// Phase C: probed media info for the staged file (top-bar readout
    /// and trim-handle seconds conversion).
    preview_duration: f64,
    preview_width: u32,
    preview_height: u32,
    preview_filmstrip: Option<std::path::PathBuf>,
    /// Phase C2b: live "after" preview for the image resizer compare
    /// slider. Regenerated (debounced) when resizer options change.
    /// `resize_preview_for` guards against stale results, same pattern
    /// as `preview_loaded_for`.
    resize_preview: Option<std::path::PathBuf>,
    resize_preview_for: Option<std::path::PathBuf>,
    resize_preview_loading: bool,
    resize_preview_generation: u64,
    /// Phase C2b: before/after compare slider divider position (0.0-1.0).
    compare_divider: f32,
    /// Media viewer zoom factor (1.0 = fit to view). Values > 1.0 zoom in,
    /// < 1.0 zoom out. Applied as a relative size multiplier on the media
    /// container inside a scroll view.
    media_zoom: f32,
    /// Real-time video playback: ffmpeg rawvideo pipe decoded on a
    /// background thread. `current_frame` is the latest decoded frame,
    /// polled from the player's channel on a timer at the native FPS.
    video_player: Option<video_player::VideoPlayer>,
    current_frame: Option<std::sync::Arc<gpui_kit::RenderImage>>,
    player_playing: bool,
}

impl Render for AppView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Layout lives in ui/shell.rs (issue #20 item 3); this crate root
        // keeps startup, window creation and the AppView state.
        self.render_shell(cx)
    }
}

impl AppView {
    /// Construct the view and its UI-only entities (issue #20 item 13):
    /// extracted from `main` so headless tests build the same view.
    /// Kit state constructors and the picker subscriptions need the
    /// window, hence the parameter.
    fn new(
        prefs: formatshift_appmodel::UiPrefs,
        theme_mode: ui::theme::ThemeMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Windows title-bar/taskbar icon (GPUI 0.3's WindowOptions::icon
        // is X11-only); no-op on the headless test platform.
        #[cfg(windows)]
        window_icon::apply(window);
        // Issue #20 item 12: the palette's interaction state is a
        // view-level entity; CommandState::new needs the window for
        // its query input.
        let command_state = cx.new(|cx| CommandState::new(window, cx));
        // Issue #20 item 12b: Kit Combobox picker. From holds the
        // registry's converter input formats; To starts empty until a
        // From is chosen (cascade below).
        let from_items: Vec<String> = formatshift_appmodel::converter_input_formats()
            .iter()
            .map(|f| f.to_string())
            .collect();
        let picker_from =
            cx.new(|cx| ComboboxState::new(SearchableVec::new(from_items), vec![], window, cx));
        let picker_to = cx.new(|cx| {
            ComboboxState::new(SearchableVec::new(Vec::<String>::new()), vec![], window, cx)
        });
        // Issue #20 item 11: panel widths live in Kit's ResizableState;
        // observing it re-renders the view while a divider is dragged.
        let shell_state = cx.new(|_| ResizableState::default());
        cx.observe(&shell_state, |_, _, cx| cx.notify()).detach();
        // The cascade and tool selection need the window, hence
        // subscribe_in rather than plain subscribe.
        let from = picker_from.clone();
        cx.subscribe_in(&from, window, |this, _, event, window, cx| {
            this.on_picker_from_event(event, window, cx);
        })
        .detach();
        let to = picker_to.clone();
        cx.subscribe_in(&to, window, |this, _, event, window, cx| {
            this.on_picker_to_event(event, window, cx);
        })
        .detach();
        // Conversion engine: two workers, events folded by the job poller.
        let (engine, engine_events) = Engine::new(2);
        // Option editors for the non-segmented specs (text, time range,
        // slider); segmented, toggle and aspect-ratio options are pure
        // pills/switch and need no entities.
        let (option_inputs, option_sliders) = Self::build_option_editors(window, cx);
        // Issue #30: keyboard tab stops. FocusHandle defaults to
        // tab_stop(false), so each handle opts in explicitly.
        let grid_focus = cx.focus_handle().tab_stop(true);
        let change_focus = cx.focus_handle().tab_stop(true);
        let convert_focus = cx.focus_handle().tab_stop(true);
        // Roving cursor: entering the grid by keyboard starts the cursor
        // on the selected tool (or the first visible one); leaving clears
        // it so the highlight never lingers.
        cx.on_focus(&grid_focus, window, |this, _, cx| {
            this.grid_focused = true;
            let tools = this.model.visible_tools();
            this.grid_cursor = Some(
                this.model
                    .selected_tool()
                    .and_then(|sel| tools.iter().position(|t| t.id == sel.id))
                    .unwrap_or(0),
            );
            cx.notify();
        })
        .detach();
        cx.on_blur(&grid_focus, window, |this, _, cx| {
            this.grid_focused = false;
            this.grid_cursor = None;
            cx.notify();
        })
        .detach();
        AppView {
            model: AppModel::new(),
            theme_mode,
            sidebar_collapsed: prefs.sidebar_collapsed,
            inspector_width: prefs.inspector_width,
            auto_check_updates: prefs.auto_check_updates,
            update_open: false,
            settings_open: false,
            drop_hover: false,
            shell_state,
            sidebar_expanded_width: 280.,
            command_state,
            command_open: false,
            shell_focus: cx.focus_handle(),
            picker_from,
            picker_to,
            option_inputs,
            option_sliders,
            grid_focus,
            change_focus,
            convert_focus,
            grid_cursor: None,
            grid_focused: false,
            preview_poster: None,
            waveform_peaks: Vec::new(),
            preview_loaded_for: None,
            preview_loading: false,
            preview_generation: 0,
            preview_duration: 0.0,
            preview_width: 0,
            preview_height: 0,
            preview_filmstrip: None,
            resize_preview: None,
            resize_preview_for: None,
            resize_preview_loading: false,
            resize_preview_generation: 0,
            compare_divider: 0.5,
            media_zoom: 1.0,
            video_player: None,
            current_frame: None,
            player_playing: false,
            engine,
            engine_events,
        }
    }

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
            auto_check_updates: self.auto_check_updates,
        };
        let _ = formatshift_appmodel::save_ui_prefs(&prefs);
    }

    /// Sidebar collapse toggle (issue #20 item 11): panel width and
    /// content mode flip together — the width through Kit's
    /// ResizableState, the mode through `sidebar_collapsed`.
    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar_collapsed = !self.sidebar_collapsed;
        let target = if self.sidebar_collapsed {
            // Kit Sidebar's collapsed icon rail width (item 11b).
            48.
        } else {
            self.sidebar_expanded_width
        };
        self.shell_state.update(cx, |state, state_cx| {
            state.resize_panel(0, px(target), window, state_cx);
        });
        self.persist_ui_prefs();
        cx.notify();
    }

    /// Ctrl+K command palette (issue #20 item 12). Opening clears the
    /// previous query and moves focus to the palette's search field;
    /// closing returns focus to the shell so Tab/arrows keep working.
    fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_open = true;
        let state = self.command_state.clone();
        state.update(cx, |state, state_cx| {
            state.set_query("", window, state_cx);
            state.focus(window, state_cx);
        });
        cx.notify();
    }

    fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.command_open = false;
        window.focus(&self.shell_focus, cx);
        cx.notify();
    }

    fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_open {
            self.close_command_palette(window, cx);
        } else {
            self.open_command_palette(window, cx);
        }
    }

    /// Picker cascade (issue #20 item 12b): a From selection change
    /// rebuilds the To items from the registry and resets To. Only
    /// Change events count — Confirm (popover close) must not wipe a
    /// To selection the user already made.
    fn on_picker_from_event(
        &mut self,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PickerEvent::Change(_) = event else {
            return;
        };
        let from = self.picker_from.read(cx).selected_value();
        let mut items: Vec<String> = from
            .as_deref()
            .map(|input| {
                formatshift_appmodel::converter_outputs(input)
                    .iter()
                    .map(|(output, _)| output.to_string())
                    .collect()
            })
            .unwrap_or_default();
        // converter_outputs is sorted by output: dedup consecutive.
        items.dedup();
        self.picker_to.update(cx, |state, state_cx| {
            state.set_items(SearchableVec::new(items), window, state_cx);
            state.clear_selection(state_cx);
        });
        cx.notify();
    }

    /// Picker tool selection (issue #20 item 12b): a To selection picks
    /// the first registry tool for the (input, output) pair, matching
    /// the old picker's dedup, and opens the inspector.
    fn on_picker_to_event(
        &mut self,
        event: &PickerEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PickerEvent::Change(_) = event else {
            return;
        };
        let from = self.picker_from.read(cx).selected_value();
        let to = self.picker_to.read(cx).selected_value();
        if let (Some(input), Some(output)) = (from, to) {
            let tool_id = formatshift_appmodel::converter_outputs(&input)
                .iter()
                .find(|(o, _)| *o == output)
                .map(|(_, id)| *id);
            if let Some(id) = tool_id {
                self.model.set_category(None);
                self.model.select_tool(Some(id));
            }
        }
        cx.notify();
    }

    /// Drag-end sync from the shell (issue #20 item 11). Kit fires
    /// `on_resize` on mouse-up only, so prefs are written once per drag:
    /// below 200px the sidebar switches to icon mode, and the inspector
    /// width is remembered while it is visible.
    fn on_shell_resized(&mut self, sizes: &[gpui_kit::Pixels]) {
        if let Some(w) = sizes.first() {
            let w = f32::from(*w);
            self.sidebar_collapsed = w < 200.;
            if !self.sidebar_collapsed {
                self.sidebar_expanded_width = w.clamp(200., 280.);
            }
        }
        if self.model.selected_tool().is_some() {
            if let Some(w) = sizes.get(2) {
                self.inspector_width = f32::from(*w).clamp(320., 480.);
            }
        }
        self.persist_ui_prefs();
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
        .with_assets(ui::assets::AppAssets)
        .run(|cx: &mut App| {
            gpui_kit::init(cx);
            // Issue #20 item 7: restore persisted UI prefs once, so the
            // Kit theme (item 11) and the view agree on the palette.
            let prefs = formatshift_appmodel::load_ui_prefs();
            let theme_mode = match prefs.theme {
                ThemePref::Dark => ui::theme::ThemeMode::Dark,
                ThemePref::Light => ui::theme::ThemeMode::Light,
            };
            // Kit components paint from Kit's global theme, which
            // defaults to light — map our palette onto it (item 11).
            ui::theme::apply_kit_theme(theme_mode, cx);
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
                move |window, cx| {
                    let view = cx.new(|cx| AppView::new(prefs, theme_mode, window, cx));
                    // Issue #12: silent background update check on
                    // startup (Windows only, setting-gated). Done here,
                    // not in AppView::new, so headless tests stay
                    // offline.
                    view.update(cx, |this, view_cx| {
                        this.start_background_update_check(view_cx);
                        this.spawn_update_scheduler(view_cx);
                        // Issue #23: refine the runtime dot from a real
                        // capability probe, off the foreground thread.
                        this.spawn_ffmpeg_probe(view_cx);
                    });
                    view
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

#[cfg(test)]
mod tests {
    use super::*;
    use formatshift_appmodel::UiPrefs;
    use gpui_kit::component::theme::{Theme, ThemeMode as KitMode};
    use gpui_kit::component::IndexPath;
    use gpui_kit::{point, Hsla, TestAppContext, VisualTestContext};

    fn test_view(cx: &mut TestAppContext) -> (Entity<AppView>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            ui::theme::apply_kit_theme(ui::theme::ThemeMode::Dark, cx);
        });
        cx.add_window_view(|window, cx| {
            AppView::new(UiPrefs::default(), ui::theme::ThemeMode::Dark, window, cx)
        })
    }

    /// Issue #20 item 13: the picker cascade and tool selection work
    /// headlessly — a From change rebuilds the To items, and a To
    /// change selects the registry tool for the (input, output) pair.
    #[gpui_kit::test]
    fn picker_cascade_selects_tool(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                let first = IndexPath {
                    section: 0,
                    row: 0,
                    column: 0,
                };
                let picked = this
                    .picker_from
                    .update(view_cx, |state, scx| state.add_selected_index(first, scx));
                assert!(picked, "From row 0 exists");
                let input = this
                    .picker_from
                    .read(view_cx)
                    .selected_value()
                    .expect("From selected");
                // Fire the same handler the subscription calls (the
                // subscription may also fire on its own; both are
                // idempotent).
                this.on_picker_from_event(
                    &PickerEvent::Change(vec![input.clone()]),
                    window,
                    view_cx,
                );
                let picked = this
                    .picker_to
                    .update(view_cx, |state, scx| state.add_selected_index(first, scx));
                assert!(picked, "To row 0 exists after the cascade");
                let output = this
                    .picker_to
                    .read(view_cx)
                    .selected_value()
                    .expect("To selected");
                this.on_picker_to_event(
                    &PickerEvent::Change(vec![output.clone()]),
                    window,
                    view_cx,
                );
                let expected = formatshift_appmodel::converter_outputs(&input)
                    .iter()
                    .find(|(o, _)| *o == output)
                    .map(|(_, id)| *id)
                    .expect("pair has a tool");
                assert_eq!(this.model.selected_tool().map(|t| t.id), Some(expected));
                assert_eq!(this.model.category(), None);
            });
        });
    }

    /// Issue #20 item 13: the Kit global theme follows our palette in
    /// both modes — mode flag plus the mapped background/sidebar/
    /// primary roles.
    #[gpui_kit::test]
    fn kit_theme_follows_our_palette(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            for mode in [ui::theme::ThemeMode::Dark, ui::theme::ThemeMode::Light] {
                ui::theme::apply_kit_theme(mode, cx);
                let theme = Theme::global(cx);
                let expected_mode = match mode {
                    ui::theme::ThemeMode::Dark => KitMode::Dark,
                    ui::theme::ThemeMode::Light => KitMode::Light,
                };
                assert_eq!(theme.mode, expected_mode);
                let tokens = ui::theme::tokens(mode);
                assert_eq!(theme.colors.background, Hsla::from(tokens.bg));
                assert_eq!(theme.colors.sidebar, Hsla::from(tokens.sidebar));
                assert_eq!(theme.colors.primary, Hsla::from(tokens.primary));
            }
        });
    }

    /// Issue #20 item 13: opening the palette clears a dirty query;
    /// closing flips the open flag back.
    #[gpui_kit::test]
    fn command_palette_open_clears_query(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.command_state.update(view_cx, |state, scx| {
                    state.set_query("mp4", window, scx);
                });
                this.open_command_palette(window, view_cx);
                assert!(this.command_open);
                assert_eq!(this.command_state.read(view_cx).query(view_cx).as_str(), "");
                this.close_command_palette(window, view_cx);
                assert!(!this.command_open);
            });
        });
    }

    /// Post-#20 polish: the input drop zone highlights while an OS file
    /// drag hovers it and clears on leave, drop, and drag cancel. Drives
    /// the real event pipeline (FileDrop events translate to
    /// MouseMove/MouseUp) against the painted window.
    #[gpui_kit::test]
    fn drop_zone_highlight_tracks_file_drag(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        let file = std::env::temp_dir().join("formatshift-drop-test.mp4");
        std::fs::write(&file, b"test").unwrap();
        let paths = gpui_kit::ExternalPaths(vec![file.clone()].into_iter().collect());

        // Select a tool so the inspector and its drop zone render.
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.model.select_tool(Some("mp4-to-gif"));
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
        });

        // Enter the window with a file drag, then sweep the window until
        // the zone reports hover (avoids hardcoding layout coordinates).
        // Draw in the same closure as the dispatch: hitboxes are per-frame.
        let mut found = None;
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Entered {
                    position: point(px(10.), px(10.)),
                    paths: paths.clone(),
                }),
                cx,
            );
            'sweep: for x in (0..1920).step_by(20) {
                for y in (0..1080).step_by(20) {
                    let p = point(px(x as f32), px(y as f32));
                    window.dispatch_event(
                        gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Pending {
                            position: p,
                        }),
                        cx,
                    );
                    if view.read(cx).drop_hover {
                        found = Some(p);
                        break 'sweep;
                    }
                }
            }
        });
        let zone = found.expect("drop zone highlights during a file drag");

        // Moving off the zone clears the highlight (mouse exit).
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Pending {
                    position: point(px(10.), px(10.)),
                }),
                cx,
            );
            assert!(!view.read(cx).drop_hover, "highlight clears on drag leave");
        });

        // Re-enter and drop: the drop handler clears the highlight and
        // stages the file.
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Pending {
                    position: zone,
                }),
                cx,
            );
            assert!(view.read(cx).drop_hover, "highlight returns on re-entry");
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Submit {
                    position: zone,
                }),
                cx,
            );
            assert!(!view.read(cx).drop_hover, "highlight clears on drop");
            assert_eq!(
                view.read(cx).model.input_files().len(),
                1,
                "drop stages the file"
            );
        });

        // New drag: highlight, cancel the session (Ended), then move the
        // plain mouse — the highlight must clear.
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Entered {
                    position: zone,
                    paths: paths.clone(),
                }),
                cx,
            );
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Pending {
                    position: zone,
                }),
                cx,
            );
            assert!(view.read(cx).drop_hover);
            window.dispatch_event(
                gpui_kit::PlatformInput::FileDrop(gpui_kit::FileDropEvent::Ended),
                cx,
            );
            window.simulate_mouse_move(zone, cx);
            assert!(
                !view.read(cx).drop_hover,
                "highlight clears after drag cancel"
            );
        });

        let _ = std::fs::remove_file(&file);
    }

    /// Issue #26: rendering must have no filesystem side effects. A
    /// requested output folder that does not exist must still not exist
    /// after the inspector has been painted — resolve_output_dir used to
    /// create_dir_all + write-probe it during render.
    #[gpui_kit::test]
    fn render_does_not_create_output_dirs(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        let requested =
            std::env::temp_dir().join(format!("formatshift-render-pure-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&requested);
        assert!(!requested.exists());

        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.model.select_tool(Some("mp4-to-gif"));
                this.model.set_output_dir(Some(requested.clone()));
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
        });

        assert!(
            !requested.exists(),
            "rendering created the requested output dir"
        );
        assert!(!requested.join(".formatshift-write-test").exists());
        let _ = std::fs::remove_dir_all(&requested);
    }

    /// Issue #30: the tool grid is one tab stop with a roving cursor —
    /// arrows move it and Enter selects the cursor tool.
    #[gpui_kit::test]
    fn tool_grid_keyboard_cursor_selects_tool(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.model.select_tool(Some("mp4-to-gif"));
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
            // Focus the grid: the cursor starts on the selected tool.
            let grid = view.read(cx).grid_focus.clone();
            window.focus(&grid, cx);
            window.draw(cx).clear(cx);
        });
        // mp4-to-gif is the first visible tool; the next in registry
        // order is mov-to-mp4.
        cx.simulate_keystrokes("right");
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| {
            let selected = view.read(cx).model.selected_tool().map(|t| t.id);
            assert_eq!(
                selected,
                Some("mov-to-mp4"),
                "Enter did not select the cursor tool"
            );
        });
    }

    /// Issue #30: Tab moves focus between tab stops (wired at the shell
    /// root), and Enter on the focused Convert button submits the staged
    /// job — Kit buttons activate natively on Enter/Space.
    #[gpui_kit::test]
    fn tab_moves_focus_and_enter_on_convert_submits(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        let input =
            std::env::temp_dir().join(format!("formatshift-kbd-{}.jpg", std::process::id()));
        std::fs::write(&input, b"not a real jpeg").unwrap();

        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                // Offline tool: no runtime gating stands between Enter
                // and the queued job.
                this.model.select_tool(Some("jpg-to-pdf"));
                this.model.set_input_files(vec![input.clone()]);
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
            let grid = view.read(cx).grid_focus.clone();
            window.focus(&grid, cx);
            window.draw(cx).clear(cx);
        });

        // Tab must move focus off the grid (shell-root wiring).
        cx.simulate_keystrokes("tab");
        cx.update(|window, cx| {
            let grid = view.read(cx).grid_focus.clone();
            assert!(
                !grid.is_focused(window),
                "Tab did not move focus off the grid"
            );
        });

        // Focus Convert directly and activate it with Enter.
        cx.update(|window, cx| {
            let convert = view.read(cx).convert_focus.clone();
            window.focus(&convert, cx);
            window.draw(cx).clear(cx);
        });
        // Native button activation needs the full key down+up pair:
        // simulate_keystrokes only dispatches KeyDown (GPUI's
        // dispatch_keystroke sends no KeyUp), so dispatch both here —
        // the same shape real OS input delivers.
        cx.update(|window, cx| {
            let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
            window.dispatch_event(
                gpui_kit::PlatformInput::KeyDown(gpui_kit::KeyDownEvent {
                    keystroke: keystroke.clone(),
                    is_held: false,
                    prefer_character_input: false,
                }),
                cx,
            );
            window.dispatch_event(
                gpui_kit::PlatformInput::KeyUp(gpui_kit::KeyUpEvent { keystroke }),
                cx,
            );
        });
        cx.update(|_, cx| {
            assert!(
                !view.read(cx).model.recent_jobs(1).is_empty(),
                "Enter on Convert did not submit a job"
            );
        });

        let _ = std::fs::remove_file(&input);
    }

    /// Issue #30: the output Change link is its own tab stop and Enter
    /// activates it (the native picker pends harmlessly in tests).
    #[gpui_kit::test]
    fn change_link_is_keyboard_operable(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.model.select_tool(Some("mp4-to-gif"));
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
            let change = view.read(cx).change_focus.clone();
            window.focus(&change, cx);
            window.draw(cx).clear(cx);
            assert!(change.is_focused(window), "Change link did not take focus");
        });
        // Enter opens the native folder picker; on the headless test
        // platform the prompt never resolves, which must not panic.
        cx.simulate_keystrokes("enter");
        cx.update(|window, cx| {
            let change = view.read(cx).change_focus.clone();
            assert!(change.is_focused(window));
        });
    }

    /// Phase A editor redesign: selecting an editor tool swaps the center
    /// pane to the workspace — drawing must not panic for any editor, with
    /// or without a staged file, and converters keep the tool grid.
    #[gpui_kit::test]
    fn editor_workspace_renders_for_all_editors(cx: &mut TestAppContext) {
        let (view, cx) = test_view(cx);
        for tool in ["video-editor", "audio-cropper", "image-resizer"] {
            cx.update(|window, cx| {
                view.update(cx, |this, view_cx| {
                    this.model.select_tool(Some(tool));
                    view_cx.notify();
                });
                window.draw(cx).clear(cx);
            });
        }

        // Staged-file branch: file card plus bottom-bar trim inputs.
        let input = std::env::temp_dir().join(format!("formatshift-ws-{}.mp4", std::process::id()));
        std::fs::write(&input, b"x").unwrap();
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.model.select_tool(Some("video-editor"));
                this.model.set_input_files(vec![input.clone()]);
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
        });
        let _ = std::fs::remove_file(&input);

        // A converter restores the tool grid center.
        cx.update(|window, cx| {
            view.update(cx, |this, view_cx| {
                this.model.select_tool(Some("mp4-to-gif"));
                view_cx.notify();
            });
            window.draw(cx).clear(cx);
        });
    }
}
