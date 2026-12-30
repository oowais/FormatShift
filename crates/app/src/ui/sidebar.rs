//! Left sidebar: app name, category nav with right-aligned counts.

use crate::AppView;
use crate::ui::theme;
use formatshift_core::types::Category;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

impl AppView {
    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let counts = self.model.category_counts();
        let total = self.model.total_tool_count();
        let current = self.model.category();

        let mut col = div()
            .flex()
            .flex_col()
            .w(px(240.))
            .h_full()
            .bg(theme::surface())
            .border_r_1()
            .border_color(theme::border())
            .p_3()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .py_3()
                    .child(div().size(px(28.)).rounded_md().bg(theme::accent()))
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
        col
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
            .when(active, |d| d.bg(theme::accent()).text_color(theme::text()))
            .when(!active, |d| {
                d.text_color(theme::text_muted())
                    .hover(|s| s.bg(theme::surface_hover()).text_color(theme::text()))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.set_category(category);
                cx.notify();
            }))
            .child(div().child(label))
            .child(div().child(format!("{count}")))
    }
}
