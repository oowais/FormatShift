//! Left sidebar (issue #20 item 4): grouped nav (Convert / Editors /
//! Utilities), collapsible to a mark rail with tooltips, full keyboard
//! navigation (Up/Down/Home/End move, Enter/Space activate, Ctrl+B
//! toggles collapse), soft-blue selection with a left indicator, muted
//! count badges, and a footer with the theme toggle + runtime status.

use crate::AppView;
use crate::ui::theme;
use crate::ui::theme::{ThemeMode, ThemeTokens};
use crate::ui::tooltip::tooltip;
use formatshift_appmodel::{RuntimeKind, RuntimeStatus};
use formatshift_core::types::Category;
use gpui::{
    AnyElement, Context, FontWeight, IntoElement, KeyDownEvent, Window, div, prelude::*, px, rgba,
};

/// One navigable sidebar row.
#[derive(Clone)]
pub(crate) struct NavEntry {
    pub id: String,
    pub label: String,
    /// Icon asset path (Kit bundle `icons/…` or ours `formatshift/icons/…`).
    pub icon: &'static str,
    pub kind: NavKind,
    pub count: Option<usize>,
}

#[derive(Clone, Copy)]
pub(crate) enum NavKind {
    /// Filter the grid by category; None = All tools.
    Category(Option<Category>),
    /// Select a tool and open the inspector.
    Tool(&'static str),
}

pub(crate) struct NavGroup {
    pub label: &'static str,
    pub entries: Vec<NavEntry>,
}

/// Render an SVG icon from the app asset source at a fixed size and color.
fn icon(path: &str, size: f32, color: gpui::Rgba) -> impl IntoElement {
    gpui::svg()
        .path(path)
        .size(px(size))
        .text_color(color)
        .flex_shrink_0()
}

impl AppView {
    /// Grouped nav model, shared by rendering and keyboard handling so
    /// both always agree on order and count.
    pub(crate) fn nav_groups(&self) -> Vec<NavGroup> {
        let counts = self.model.category_counts();
        let count_of = |c: Category| counts.iter().find(|(cc, _)| *cc == c).map(|(_, n)| *n);
        let mut convert = vec![NavEntry {
            id: "nav-all".into(),
            label: "All tools".into(),
            icon: "icons/layout-dashboard.svg",
            kind: NavKind::Category(None),
            count: Some(self.model.total_tool_count()),
        }];
        for (category, icon, slug) in [
            (Category::Video, "formatshift/icons/video.svg", "video"),
            (Category::Audio, "icons/mic.svg", "audio"),
            (Category::Image, "formatshift/icons/image.svg", "image"),
            (Category::Documents, "icons/file-text.svg", "documents"),
        ] {
            convert.push(NavEntry {
                id: format!("nav-{slug}"),
                label: category.label().into(),
                icon,
                kind: NavKind::Category(Some(category)),
                count: count_of(category),
            });
        }
        let tool_entry = |id: &'static str, label: &'static str, icon: &'static str| NavEntry {
            id: format!("nav-{id}"),
            label: label.into(),
            icon,
            kind: NavKind::Tool(id),
            count: None,
        };
        vec![
            NavGroup {
                label: "Convert",
                entries: convert,
            },
            NavGroup {
                label: "Editors",
                entries: vec![
                    tool_entry("video-editor", "Video editor", "formatshift/icons/video.svg"),
                    tool_entry("audio-cropper", "Audio cropper", "formatshift/icons/scissors.svg"),
                    tool_entry("image-resizer", "Image resizer", "icons/maximize.svg"),
                ],
            },
            NavGroup {
                label: "Utilities",
                entries: vec![
                    tool_entry("privacy-cleaner", "Privacy cleaner", "icons/eye-off.svg"),
                    tool_entry("video-to-frames", "Video to frames", "icons/frame.svg"),
                ],
            },
        ]
    }

    fn nav_entries_flat(&self) -> Vec<NavEntry> {
        self.nav_groups()
            .into_iter()
            .flat_map(|g| g.entries)
            .collect()
    }

    fn activate_nav(&mut self, kind: NavKind) {
        match kind {
            NavKind::Category(category) => self.model.set_category(category),
            NavKind::Tool(id) => {
                self.model.set_category(None);
                self.model.select_tool(Some(id));
            }
        }
    }

    fn nav_entry_active(&self, kind: NavKind) -> bool {
        match kind {
            NavKind::Category(category) => self.model.category() == category,
            NavKind::Tool(id) => self.model.selected_tool().map(|t| t.id) == Some(id),
        }
    }

    /// Keyboard contract (issue #20 items 4/7): Up/Down/Home/End move the
    /// focus row, Enter/Space activate it, Ctrl+B toggles collapse.
    /// Unhandled keys propagate so they still reach other controls.
    pub(crate) fn handle_nav_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control;
        let len = self.nav_entries_flat().len();
        if len == 0 {
            return;
        }
        match (ctrl, key) {
            (true, "b") => {
                self.toggle_sidebar(window, cx);
            }
            (false, "up") => {
                self.nav_focus = self.nav_focus.saturating_sub(1);
                self.nav_focus_visible = true;
            }
            (false, "down") => {
                self.nav_focus = (self.nav_focus + 1).min(len - 1);
                self.nav_focus_visible = true;
            }
            (false, "home") => {
                self.nav_focus = 0;
                self.nav_focus_visible = true;
            }
            (false, "end") => {
                self.nav_focus = len - 1;
                self.nav_focus_visible = true;
            }
            (false, "enter") | (false, "space") => {
                if let Some(entry) = self.nav_entries_flat().get(self.nav_focus) {
                    let kind = entry.kind;
                    self.activate_nav(kind);
                }
            }
            _ => {
                cx.propagate();
                return;
            }
        }
        cx.notify();
    }

    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.sidebar_collapsed {
            self.render_sidebar_collapsed(cx).into_any_element()
        } else {
            self.render_sidebar_expanded(cx).into_any_element()
        }
    }

    fn render_sidebar_expanded(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let groups = self.nav_groups();
        let mut flat = 0usize;
        let mut nav = div()
            .id("sidebar-nav")
            .track_focus(&self.nav_focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_nav_key(event, window, cx);
            }))
            .flex()
            .flex_col()
            .gap_1()
            .flex_1()
            .overflow_y_scroll()
            .px_2()
            .pb_2();

        for group in &groups {
            nav = nav.child(
                div()
                    .px_2()
                    .pt_3()
                    .pb_1()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text_muted)
                    .child(group.label.to_uppercase()),
            );
            for entry in &group.entries {
                let idx = flat;
                flat += 1;
                nav = nav.child(self.nav_row(entry, idx, false, t, cx));
            }
        }

        // Issue #20 item 11: the shell's ResizablePanelGroup owns the
        // width; the sidebar fills its panel and clips during drags.
        // Kit's resize handle paints the divider, so no inner border here.
        div()
            .flex()
            .flex_col()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(t.sidebar)
            .child(self.sidebar_header(false, t, cx))
            .child(nav)
            .child(self.runtime_status_row(false, t, cx))
            .child(self.sidebar_footer(false, t, cx))
    }

    fn render_sidebar_collapsed(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let groups = self.nav_groups();
        let mut flat = 0usize;
        let mut nav = div()
            .id("sidebar-nav")
            .track_focus(&self.nav_focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.handle_nav_key(event, window, cx);
            }))
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .flex_1()
            .overflow_y_scroll()
            .px_2()
            .pb_2();

        for group in &groups {
            nav = nav.child(div().h(px(1.)).w_full().my_2().bg(t.border));
            for entry in &group.entries {
                let idx = flat;
                flat += 1;
                nav = nav.child(self.nav_row(entry, idx, true, t, cx));
            }
        }

        div()
            .flex()
            .flex_col()
            .items_center()
            .w_full()
            .h_full()
            .overflow_hidden()
            .bg(t.sidebar)
            .child(self.sidebar_header(true, t, cx))
            .child(nav)
            .child(self.runtime_status_row(true, t, cx))
            .child(self.sidebar_footer(true, t, cx))
    }

    /// One nav row; `collapsed` switches between the full row (indicator,
    /// label, count badge) and the rail mark (short label + tooltip).
    fn nav_row(
        &mut self,
        entry: &NavEntry,
        flat_idx: usize,
        collapsed: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let active = self.nav_entry_active(entry.kind);
        let focused = self.nav_focus_visible && self.nav_focus == flat_idx;
        let kind = entry.kind;
        let handle = self.nav_focus_handle.clone();
        let row = div()
            .id(entry.id.clone())
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .px_2()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .border_1()
            .border_color(if focused {
                t.focus_ring
            } else {
                rgba(0x00000000)
            })
            .when(active, |d| d.bg(t.selection_soft))
            .when(!active, |d| d.hover(|s| s.bg(t.surface_hover)))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.nav_focus = flat_idx;
                this.nav_focus_visible = false;
                this.activate_nav(kind);
                window.focus(&handle, cx);
                cx.notify();
            }));

        if collapsed {
            let text = match entry.count {
                Some(n) => format!("{} ({n})", entry.label),
                None => entry.label.clone(),
            };
            row.child(
                div().w_full().flex().justify_center().child(icon(
                    entry.icon,
                    20.,
                    if active { t.selection_text } else { t.text_muted },
                )),
            )
            .tooltip(tooltip(text, t))
        } else {
            row.child(
                div()
                    .w(px(3.))
                    .h(px(16.))
                    .rounded_full()
                    .bg(if active { t.primary } else { rgba(0x00000000) }),
            )
            .child(icon(
                entry.icon,
                16.,
                if active { t.selection_text } else { t.text_muted },
            ))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(if active {
                        t.selection_text
                    } else {
                        t.text_muted
                    })
                    .child(entry.label.clone()),
            )
            .when_some(entry.count, |d, n| {
                d.child(
                    div()
                        .px_2()
                        .rounded_md()
                        .bg(t.surface_hover)
                        .text_xs()
                        .text_color(t.text_muted)
                        .child(format!("{n}")),
                )
            })
        }
    }

    fn sidebar_header(
        &mut self,
        collapsed: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mark = gpui::svg()
            .path("formatshift/icons/mark.svg")
            .size(px(28.))
            .flex_shrink_0();
        // Label describes the action the button performs.
        let action_text = if collapsed {
            "Expand (Ctrl+B)"
        } else {
            "Collapse (Ctrl+B)"
        };
        let toggle = div()
            .id("sidebar-collapse")
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .text_color(t.text_muted)
            .hover(|s| s.bg(t.surface_hover).text_color(t.text))
            .child(
                gpui::svg()
                    .path(if collapsed {
                        "icons/panel-left-open.svg"
                    } else {
                        "icons/panel-left-close.svg"
                    })
                    .size(px(16.))
                    .text_color(t.text_muted),
            )
            .tooltip(tooltip(action_text.to_string(), t))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_sidebar(window, cx);
            }));

        if collapsed {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .px_2()
                .py_3()
                .child(mark)
                .child(toggle)
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py_3()
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .child("FormatShift"),
                )
                .child(toggle)
        }
    }

    fn sidebar_footer(
        &mut self,
        collapsed: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mode_label = match self.theme_mode {
            ThemeMode::Dark => "Dark",
            ThemeMode::Light => "Light",
        };
        // Icon buttons (maintainer feedback): compact glyphs with
        // tooltips instead of full-width rows — the footer stays one
        // short row in both sidebar modes. Lucide moon/sun/settings
        // icons replace the earlier unicode glyphs.
        let theme_icon = match self.theme_mode {
            ThemeMode::Dark => "icons/moon.svg",
            ThemeMode::Light => "icons/sun.svg",
        };
        let theme_button = div()
            .id("theme-toggle")
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .cursor_pointer()
            .text_color(t.text_muted)
            .hover(|s| s.bg(t.surface_hover).text_color(t.text))
            .child(icon(theme_icon, 18., t.text_muted))
            .tooltip(tooltip(
                format!("Theme: {mode_label} (click to toggle)"),
                t,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                this.theme_mode = match this.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                // Keep Kit's global theme in step so its components
                // (resize handles, sidebar) follow the toggle.
                theme::apply_kit_theme(this.theme_mode, cx);
                this.persist_ui_prefs();
                cx.notify();
            }));
        let settings_button = div()
            .id("sidebar-settings")
            .size(px(34.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_md()
            .text_color(t.text_muted)
            .opacity(0.5)
            .child(icon("icons/settings.svg", 18., t.text_muted))
            .tooltip(tooltip(
                "Settings — planned, not implemented yet".to_string(),
                t,
            ));
        div()
            .flex()
            .items_center()
            .gap_1()
            .border_t_1()
            .border_color(t.border)
            .px_2()
            .py_2()
            .when(collapsed, |d| d.justify_center())
            .when(!collapsed, |d| d.justify_end())
            .child(theme_button)
            .child(settings_button)
    }

    /// Compact runtime status (maintainer feedback): one short row of
    /// status chips instead of a card — dot + label, tooltip carries the
    /// status, click opens the download dialog when action is needed
    /// (issue #17). Collapsed mode shows the dots only.
    fn runtime_status_row(
        &mut self,
        collapsed: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut row = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .py_1()
            .when(collapsed, |d| d.justify_center());
        for (kind, label) in [
            (RuntimeKind::Ffmpeg, "FFmpeg"),
            (RuntimeKind::Upscaler, "AI upscaler"),
        ] {
            let status = self.model.runtime_status(kind);
            let color = match status {
                RuntimeStatus::Ready => t.ok,
                RuntimeStatus::Failed => t.error,
                RuntimeStatus::Downloading => t.primary,
                RuntimeStatus::Missing => t.text_muted,
            };
            let status_text = match status {
                RuntimeStatus::Ready => "installed".to_string(),
                RuntimeStatus::Missing => "not installed — click to download".to_string(),
                RuntimeStatus::Downloading => format!(
                    "downloading {}%",
                    (self.model.download_progress() * 100.0).round() as u32
                ),
                RuntimeStatus::Failed => "download failed — click to retry".to_string(),
            };
            row = row.child(
                div()
                    .id(format!("runtime-chip-{label}"))
                    .flex()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover))
                    .child(div().size(px(8.)).rounded_full().bg(color))
                    .when(!collapsed, |d| {
                        d.child(div().text_xs().text_color(t.text_muted).child(label))
                    })
                    .tooltip(tooltip(format!("{label}: {status_text}"), t))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if matches!(
                            this.model.runtime_status(kind),
                            RuntimeStatus::Missing | RuntimeStatus::Failed
                        ) {
                            this.model.open_runtime_dialog(kind);
                            cx.notify();
                        }
                    })),
            );
        }
        row
    }
}
