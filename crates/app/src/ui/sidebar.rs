//! Left sidebar: app name, category nav with right-aligned counts.

use crate::AppView;
use crate::ui::theme;
use formatshift_appmodel::{RuntimeKind, RuntimeStatus};
use formatshift_core::types::Category;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

impl AppView {
    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts = self.model.category_counts();
        let total = self.model.total_tool_count();
        let current = self.model.category();
        let t = theme::tokens(self.theme_mode);

        let mut col = div()
            .flex()
            .flex_col()
            .w(px(240.))
            .h_full()
            .bg(t.sidebar)
            .border_r_1()
            .border_color(t.border)
            .p_3()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_3()
                    .child(div().size(px(28.)).rounded_md().bg(t.primary))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child("FormatShift"),
                    ),
            )
            .child(self.nav_item("cat-all", "All tools", total, current.is_none(), None, cx));

        for (category, count) in counts {
            col = col.child(self.nav_item(
                &format!("cat-{}", category.label()),
                category.label(),
                count,
                current == Some(category),
                Some(category),
                cx,
            ));
        }
        col.child(self.runtime_card(cx))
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

    fn nav_item(
        &mut self,
        id: &str,
        label: &'static str,
        count: usize,
        active: bool,
        category: Option<Category>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = id.to_string();
        let t = theme::tokens(self.theme_mode);
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .px_3()
            .py_2()
            .rounded_md()
            .cursor_pointer()
            .when(active, |d| d.bg(t.primary).text_color(t.on_primary))
            .when(!active, |d| {
                d.text_color(t.text_muted)
                    .hover(|s| s.bg(t.surface_hover).text_color(t.text))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.set_category(category);
                cx.notify();
            }))
            .child(div().child(label))
            .child(div().child(format!("{count}")))
    }
}
