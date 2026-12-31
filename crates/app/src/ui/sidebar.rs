//! Left sidebar (issue #20 items 4/11b): GPUI Kit `Sidebar` container
//! with `SidebarGroup` sections and `SidebarMenu` rows. Kit provides the
//! row rendering, the collapsed icon rail with tooltips, the count-badge
//! suffix slot, and the keyboard contract (Up/Down/Home/End move across
//! all menus, Enter/Space activate, one shared Tab stop). Ctrl+B stays
//! ours: Kit's menus ignore modified keystrokes, so it bubbles up to the
//! wrapper at the bottom of `render_sidebar`.
//!
//! Width and collapse stay driven by the shell's ResizablePanelGroup
//! (item 11a). The sidebar uses a non-pixel width so Kit skips its
//! width-animation wrapper: expanded, it fills the panel at any drag
//! width; collapsed, it renders Kit's 48px icon rail, matching the
//! panel's snap target.

use crate::ui::theme;
use crate::ui::theme::{ThemeMode, ThemeTokens};
use crate::ui::tooltip::tooltip;
use crate::AppView;
use formatshift_appmodel::{RuntimeKind, RuntimeStatus};
use formatshift_core::types::Category;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarCollapsible, SidebarGroup, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::Icon;
use gpui_kit::{div, prelude::*, px, AnyElement, Context, FontWeight, IntoElement, KeyDownEvent};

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
fn icon(path: &str, size: f32, color: gpui_kit::Rgba) -> impl IntoElement {
    gpui_kit::svg()
        .path(path)
        .size(px(size))
        .text_color(color)
        .flex_shrink_0()
}

impl AppView {
    /// Grouped nav model, shared by rendering and intent handling so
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
                    tool_entry(
                        "video-editor",
                        "Video editor",
                        "formatshift/icons/video.svg",
                    ),
                    tool_entry(
                        "audio-cropper",
                        "Audio cropper",
                        "formatshift/icons/scissors.svg",
                    ),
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

    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let t = theme::tokens(self.theme_mode);
        let collapsed = self.sidebar_collapsed;
        let view = cx.entity().downgrade();

        let mut groups = Vec::new();
        for group in self.nav_groups() {
            let mut items = Vec::new();
            for entry in group.entries {
                let kind = entry.kind;
                let active = self.nav_entry_active(kind);
                let click_view = view.clone();
                let icon = Icon::default().path(entry.icon);
                let icon = if collapsed {
                    icon.size_5()
                } else {
                    icon.size_4()
                };
                let mut item = SidebarMenuItem::new(entry.label.clone())
                    .id(entry.id.clone())
                    .icon(icon)
                    .active(active)
                    // Kit item handlers are plain closures, not view
                    // listeners, so the view is captured weakly.
                    .on_click(move |_, _, cx| {
                        let _ = click_view.update(cx, |this, view_cx| {
                            this.activate_nav(kind);
                            view_cx.notify();
                        });
                    });
                if let Some(count) = entry.count {
                    // Suffix slot: Kit hides it while collapsed.
                    item = item.suffix(move |_, _| {
                        div()
                            .px_2()
                            .rounded_md()
                            .bg(t.surface_hover)
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(format!("{count}"))
                    });
                }
                items.push(item);
            }
            groups.push(SidebarGroup::new(group.label).child(SidebarMenu::new().children(items)));
        }

        let sidebar = Sidebar::new("nav")
            .w_full()
            .collapsible(SidebarCollapsible::Icon)
            .collapsed(collapsed)
            .header(self.sidebar_header(collapsed, t, cx))
            .footer(
                div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .children(self.render_update_chip(collapsed, t, cx))
                    .child(self.runtime_status_row(collapsed, t, cx))
                    .child(self.sidebar_footer(collapsed, t, cx)),
            )
            .children(groups);

        div()
            .id("sidebar-root")
            .w_full()
            .h_full()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.control && event.keystroke.key.as_str() == "b" {
                    this.toggle_sidebar(window, cx);
                }
            }))
            .child(sidebar)
            .into_any_element()
    }

    fn sidebar_header(
        &mut self,
        collapsed: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mark = gpui_kit::svg()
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
                gpui_kit::svg()
                    .path(if collapsed {
                        "icons/panel-left-open.svg"
                    } else {
                        "icons/panel-left-close.svg"
                    })
                    .size(px(16.))
                    .text_color(t.text_muted),
            )
            .tooltip(tooltip(action_text.to_string()))
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_sidebar(window, cx);
            }));

        if collapsed {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .w_full()
                .px_2()
                .py_3()
                .child(mark)
                .child(toggle)
        } else {
            div()
                .flex()
                .items_center()
                .gap_2()
                .w_full()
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
            .tooltip(tooltip(format!("Theme: {mode_label} (click to toggle)")))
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
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_hover).text_color(t.text))
            .child(icon("icons/settings.svg", 18., t.text_muted))
            .tooltip(tooltip("Settings".to_string()))
            .on_click(cx.listener(|this, _, _, cx| {
                this.settings_open = true;
                cx.notify();
            }));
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
                    .tooltip(tooltip(format!("{label}: {status_text}")))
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
