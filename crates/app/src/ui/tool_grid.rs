//! Center pane: page heading, search box, and the tool card grid
//! generated from the registry via the model.

use crate::AppView;
use crate::ui::theme;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

impl AppView {
    pub(crate) fn render_center(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = match self.model.category() {
            Some(c) => c.label(),
            None => "All tools",
        };
        let selected = self.model.selected_tool().map(|t| t.id);
        let tools = self.model.visible_tools();

        let mut grid = div().flex().flex_wrap().gap_3();
        for tool in tools {
            let is_selected = selected == Some(tool.id);
            grid = grid.child(
                div()
                    .id(tool.id)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w(px(220.))
                    .p_4()
                    .rounded_lg()
                    .border_1()
                    .cursor_pointer()
                    .border_color(if is_selected {
                        theme::accent()
                    } else {
                        theme::border()
                    })
                    .when(is_selected, |d| d.bg(theme::accent()))
                    .when(!is_selected, |d| {
                        d.bg(theme::surface()).hover(|s| s.bg(theme::surface_hover()))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.model.select_tool(Some(tool.id));
                        cx.notify();
                    }))
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(tool.title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(if is_selected {
                                theme::text()
                            } else {
                                theme::text_muted()
                            })
                            .child(tool.description),
                    ),
            );
        }

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .gap_4()
            .p_6()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child(heading),
                    )
                    .child(self.render_search_box()),
            )
            .child(
                div()
                    .id("tool-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(grid),
            )
    }

    fn render_search_box(&self) -> impl IntoElement {
        // Text-input wiring (focus, Ctrl+K, keystrokes) is the next
        // iteration; the box already reflects model state.
        let text = if self.model.search().is_empty() {
            "Search, like \"mov to mp4\"   (Ctrl K)".to_string()
        } else {
            self.model.search().to_string()
        };
        div()
            .id("search")
            .px_3()
            .py_2()
            .rounded_md()
            .bg(theme::surface())
            .border_1()
            .border_color(theme::border())
            .text_sm()
            .text_color(theme::text_muted())
            .child(text)
    }
}
