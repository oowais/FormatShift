//! Center pane: page heading, search box, and the responsive tool card
//! grid generated from the registry via the model (issue #20 item 5).
//!
//! Cards use flex-basis + grow inside a wrapping row: 240px basis, no
//! shrink, grow to fill each row — so the column count emerges from the
//! available width (1 narrow / 2 medium / 3+ wide) with no measurement
//! code, and the grid fills its container without dead space.

use crate::AppView;
use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use formatshift_core::types::{Category, Tool};
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

impl AppView {
    pub(crate) fn render_center(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let heading = match self.model.category() {
            Some(c) => c.label(),
            None => "All tools",
        };
        let selected = self.model.selected_tool().map(|t| t.id);
        let tools = self.model.visible_tools();
        let t = theme::tokens(self.theme_mode);
        let grouped = self.model.category().is_none();

        let mut scroll = div()
            .id("tool-scroll")
            .flex_1()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_4()
            .w_full();

        if grouped {
            // Category section headings in the All tools view (item 5).
            for category in Category::ALL {
                let items: Vec<&'static Tool> = tools
                    .iter()
                    .copied()
                    .filter(|tool| tool.category == category)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                scroll = scroll
                    .child(
                        div()
                            .px_1()
                            .pt_2()
                            .text_xs()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_muted)
                            .child(format!(
                                "{} · {}",
                                category.label().to_uppercase(),
                                items.len()
                            )),
                    )
                    .child(self.tool_grid(&items, selected, t, cx));
            }
        } else {
            scroll = scroll.child(self.tool_grid(&tools, selected, t, cx));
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
            .child(scroll)
    }

    /// Wrapping row of responsive cards (issue #20 item 5).
    fn tool_grid(
        &mut self,
        tools: &[&'static Tool],
        selected: Option<&'static str>,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut grid = div().flex().flex_wrap().gap_3().w_full();
        for tool in tools {
            grid = grid.child(self.tool_card(tool, selected == Some(tool.id), t, cx));
        }
        grid
    }

    fn tool_card(
        &mut self,
        tool: &'static Tool,
        is_selected: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let id = tool.id;
        div()
            .id(id)
            .flex()
            .flex_col()
            .gap_1()
            // Responsive sizing: 240px basis, never shrink below it,
            // grow to fill leftover row space.
            .flex_basis(px(240.))
            .flex_grow(1.)
            .flex_shrink(0.)
            .h(px(92.))
            .overflow_hidden()
            .p_4()
            .rounded_lg()
            .border_1()
            .cursor_pointer()
            .border_color(if is_selected { t.primary } else { t.border })
            .when(is_selected, |d| d.bg(t.selection_soft))
            .when(!is_selected, |d| {
                d.bg(t.surface).hover(|s| s.bg(t.surface_hover))
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.model.select_tool(Some(id));
                cx.notify();
            }))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(if is_selected {
                        t.selection_text
                    } else {
                        t.text
                    })
                    .child(tool.title),
            )
            .child(
                div()
                    .text_xs()
                    .line_clamp(2)
                    .text_color(if is_selected {
                        t.selection_text
                    } else {
                        t.text_muted
                    })
                    .child(tool.description),
            )
    }

    fn render_search_box(&self) -> impl IntoElement {
        // Text-input wiring (focus, Ctrl+K, keystrokes) is the next
        // iteration; the box already reflects model state.
        let t = theme::tokens(self.theme_mode);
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
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .text_sm()
            .text_color(t.text_muted)
            .child(text)
    }
}
