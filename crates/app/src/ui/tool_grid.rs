//! Center pane: page heading, search box, the convert picker (cascading
//! from→to comboboxes, maintainer request), and the responsive tool card
//! grid generated from the registry via the model (issue #20 item 5).
//!
//! Cards use flex-basis + grow inside a wrapping row: 240px basis, no
//! shrink, grow to fill each row — so the column count emerges from the
//! available width (1 narrow / 2 medium / 3+ wide) with no measurement
//! code, and the grid fills its container without dead space.
//!
//! The picker's text fields are keystroke-driven (Keystroke.key_char):
//! type to filter, Up/Down to move the highlight, Enter to select,
//! Escape to close; mouse clicks open the field and select options,
//! and long lists scroll. Selecting a from→to pair selects the matching
//! tool, which opens the inspector.

use crate::AppView;
use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use formatshift_core::types::{Category, Tool};
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};
use gpui_kit::component::combobox::Combobox;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::label::Label;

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
                    .child(self.render_search_box(cx)),
            )
            .child(self.render_convert_picker(cx))
            .child(scroll)
    }

    /// Convert picker (issue #20 item 12b): Kit Combobox fields. From
    /// lists the registry's converter input formats; To lists the
    /// outputs valid for the From selection (cascade + tool selection
    /// live in main.rs subscriptions). Kit renders the dropdown as a
    /// popover, so open lists no longer push the grid down.
    fn render_convert_picker(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let from_selected = self.picker_from.read(cx).selected_value();
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(
                div().w(px(280.)).child(
                    Combobox::new(&self.picker_from)
                        .placeholder("From — type or pick a format")
                        .highlight_matches(true),
                ),
            )
            .child(div().mt_2().text_color(t.text_muted).child("→"))
            .child(
                div().w(px(280.)).child(
                    Combobox::new(&self.picker_to)
                        .placeholder("To — pick a from format first")
                        .highlight_matches(true)
                        .disabled(from_selected.is_none()),
                ),
            )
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
                // Issue #20 item 12b: Kit Label puts the title in the
                // accessibility tree; the id keeps loop-built labels
                // distinct for assistive technology.
                Label::new(tool.title)
                    .id(format!("card-title-{}", tool.id))
                    .font_weight(FontWeight::BOLD)
                    .text_color(if is_selected {
                        t.selection_text
                    } else {
                        t.text
                    }),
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

    fn render_search_box(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // Issue #20 item 12: the box opens the Ctrl+K command palette;
        // it already reflects model state. Item 12b: the shortcut hint
        // is a Kit Kbd chip instead of plain text.
        let t = theme::tokens(self.theme_mode);
        let text = if self.model.search().is_empty() {
            "Search, like \"mov to mp4\"".to_string()
        } else {
            self.model.search().to_string()
        };
        div()
            .id("search")
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_2()
            .rounded_md()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .text_sm()
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(|s| s.border_color(t.focus_ring))
            .on_click(cx.listener(|this, _, window, cx| {
                this.open_command_palette(window, cx);
            }))
            .child(div().child(text))
            .child(Kbd::label("Ctrl K"))
    }
}
