//! Left sidebar (issue #20 item 4): grouped nav (Convert / Editors /
//! Utilities), collapsible to a mark rail with tooltips, full keyboard
//! navigation (Up/Down/Home/End move, Enter/Space activate, Ctrl+B
//! toggles collapse), soft-blue selection with a left indicator, muted
//! count badges, and a footer with the theme toggle + runtime status.

use crate::AppView;
use crate::ui::theme;
use crate::ui::theme::{ThemeMode, ThemeTokens};
use formatshift_appmodel::{RuntimeKind, RuntimeStatus};
use formatshift_core::types::Category;
use gpui::{
    AnyElement, AnyView, AppContext, Context, FontWeight, IntoElement, KeyDownEvent, Render, Window,
    div, prelude::*, px, rgba,
};

/// One navigable sidebar row.
#[derive(Clone)]
pub(crate) struct NavEntry {
    pub id: String,
    pub label: String,
    /// Short mark shown in the collapsed rail.
    pub short: &'static str,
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

/// Tooltip content: GPUI tooltips are views (AnyView wraps an entity).
struct SidebarTooltip {
    text: String,
    tokens: ThemeTokens,
}

impl Render for SidebarTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens;
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .text_xs()
            .text_color(t.text)
            .child(self.text.clone())
    }
}

fn tooltip(text: String, t: ThemeTokens) -> impl Fn(&mut Window, &mut gpui::App) -> AnyView {
    move |_, app| AnyView::from(app.new(|_| SidebarTooltip {
        text: text.clone(),
        tokens: t,
    }))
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
            short: "All",
            kind: NavKind::Category(None),
            count: Some(self.model.total_tool_count()),
        }];
        for (category, short) in [
            (Category::Video, "Vid"),
            (Category::Audio, "Aud"),
            (Category::Image, "Img"),
            (Category::Documents, "Doc"),
        ] {
            convert.push(NavEntry {
                id: format!("nav-{short}"),
                label: category.label().into(),
                short,
                kind: NavKind::Category(Some(category)),
                count: count_of(category),
            });
        }
        let tool_entry = |id: &'static str, label: &'static str, short: &'static str| NavEntry {
            id: format!("nav-{id}"),
            label: label.into(),
            short,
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
                    tool_entry("video-editor", "Video editor", "VE"),
                    tool_entry("audio-cropper", "Audio cropper", "AC"),
                    tool_entry("image-resizer", "Image resizer", "IR"),
                ],
            },
            NavGroup {
                label: "Utilities",
                entries: vec![
                    tool_entry("privacy-cleaner", "Privacy cleaner", "PC"),
                    tool_entry("video-to-frames", "Video to frames", "VF"),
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
    pub(crate) fn handle_nav_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control;
        let len = self.nav_entries_flat().len();
        if len == 0 {
            return;
        }
        match (ctrl, key) {
            (true, "b") => self.sidebar_collapsed = !self.sidebar_collapsed,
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.handle_nav_key(event, cx);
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

        div()
            .flex()
            .flex_col()
            .w(px(280.))
            .h_full()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .child(self.sidebar_header(false, t, cx))
            .child(nav)
            .child(self.runtime_card(cx))
            .child(self.sidebar_footer(false, t, cx))
    }

    fn render_sidebar_collapsed(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let groups = self.nav_groups();
        let mut flat = 0usize;
        let mut nav = div()
            .id("sidebar-nav")
            .track_focus(&self.nav_focus_handle)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _window, cx| {
                this.handle_nav_key(event, cx);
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
            .w(px(72.))
            .h_full()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .child(self.sidebar_header(true, t, cx))
            .child(nav)
            .child(self.runtime_dots(t, cx))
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
                div()
                    .w_full()
                    .text_center()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if active {
                        t.selection_text
                    } else {
                        t.text_muted
                    })
                    .child(entry.short),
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
        let mark = div().size(px(28.)).rounded_md().bg(t.primary);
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
            .child(if collapsed { ">>" } else { "<<" })
            .tooltip(tooltip(action_text.to_string(), t))
            .on_click(cx.listener(|this, _, _, cx| {
                this.sidebar_collapsed = !this.sidebar_collapsed;
                cx.notify();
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
        let toggle = div()
            .id("theme-toggle")
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px_2()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .text_sm()
            .text_color(t.text_muted)
            .hover(|s| s.bg(t.surface_hover).text_color(t.text))
            .on_click(cx.listener(|this, _, _, cx| {
                this.theme_mode = match this.theme_mode {
                    ThemeMode::Dark => ThemeMode::Light,
                    ThemeMode::Light => ThemeMode::Dark,
                };
                cx.notify();
            }));

        if collapsed {
            let mark = match self.theme_mode {
                ThemeMode::Dark => "D",
                ThemeMode::Light => "L",
            };
            div()
                .border_t_1()
                .border_color(t.border)
                .p_2()
                .child(
                    toggle
                        .child(
                            div()
                                .w_full()
                                .text_center()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(mark),
                        )
                        .tooltip(tooltip(
                            format!("Theme: {mode_label} (click to toggle)"),
                            t,
                        )),
                )
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .border_t_1()
                .border_color(t.border)
                .p_2()
                .child(
                    toggle
                        .child(div().child("Theme"))
                        .child(div().text_xs().child(mode_label))
                        .tooltip(tooltip("Toggle dark / light theme".to_string(), t)),
                )
                .child(
                    div()
                        .id("sidebar-settings")
                        .flex()
                        .items_center()
                        .justify_between()
                        .w_full()
                        .px_2()
                        .py_2()
                        .rounded_md()
                        .text_sm()
                        .text_color(t.text_muted)
                        .opacity(0.5)
                        .child(div().child("Settings"))
                        .child(div().text_xs().child("Soon"))
                        .tooltip(tooltip("Planned — not implemented yet".to_string(), t)),
                )
        }
    }

    /// Collapsed runtime status: one dot per runtime, tooltip + click to
    /// open the download dialog when action is needed (issue #17).
    fn runtime_dots(&mut self, t: ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div()
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .py_2()
            .border_t_1()
            .border_color(t.border);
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
                RuntimeStatus::Missing => "not installed".to_string(),
                RuntimeStatus::Downloading => format!(
                    "downloading {}%",
                    (self.model.download_progress() * 100.0).round() as u32
                ),
                RuntimeStatus::Failed => "download failed".to_string(),
            };
            row = row.child(
                div()
                    .id(format!("runtime-dot-{label}"))
                    .size(px(10.))
                    .rounded_full()
                    .bg(color)
                    .cursor_pointer()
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

    /// Bottom status card: runtime availability + one-click download
    /// (issue #17). Sits below the nav via `mt_auto`.
    fn runtime_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        div()
            .mt_auto()
            .flex()
            .flex_col()
            .gap_2()
            .rounded_md()
            .bg(t.bg)
            .border_1()
            .border_color(t.border)
            .p_3()
            .child(
                div()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child("Runtimes"),
            )
            .child(self.runtime_row(RuntimeKind::Ffmpeg, "FFmpeg", cx))
            .child(self.runtime_row(RuntimeKind::Upscaler, "AI upscaler", cx))
    }

    fn runtime_row(
        &mut self,
        kind: RuntimeKind,
        label: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let status = self.model.runtime_status(kind);
        let t = theme::tokens(self.theme_mode);
        let status_text = match status {
            RuntimeStatus::Ready => "Installed".to_string(),
            RuntimeStatus::Missing => "Not installed".to_string(),
            RuntimeStatus::Downloading => format!(
                "Downloading {}%",
                (self.model.download_progress() * 100.0).round() as u32
            ),
            RuntimeStatus::Failed => "Download failed".to_string(),
        };
        let status_color = match status {
            RuntimeStatus::Ready => t.ok,
            RuntimeStatus::Failed => t.error,
            _ => t.text_muted,
        };
        let button_label = match status {
            RuntimeStatus::Failed => Some("Retry"),
            RuntimeStatus::Missing => Some("Download"),
            _ => None,
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(div().text_sm().child(label))
                    .child(
                        div()
                            .text_xs()
                            .text_color(status_color)
                            .child(status_text),
                    ),
            )
            .when_some(button_label, |d, text| {
                d.child(
                    div()
                        .id(format!("runtime-download-{label}"))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(t.primary)
                        .text_color(t.on_primary)
                        .text_xs()
                        .cursor_pointer()
                        .child(text)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.model.open_runtime_dialog(kind);
                            cx.notify();
                        })),
                )
            })
    }
}
