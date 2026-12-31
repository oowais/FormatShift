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
use crate::ComboboxState;
use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use formatshift_core::types::{Category, Tool};
use gpui::{Context, FontWeight, IntoElement, KeyDownEvent, Window, div, prelude::*, px};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::label::Label;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum PickerSide {
    From,
    To,
}

impl PickerSide {
    fn as_str(self) -> &'static str {
        match self {
            PickerSide::From => "from",
            PickerSide::To => "to",
        }
    }
}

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

    /// Convert picker: from→to comboboxes above the grid (maintainer
    /// request: "picker above grid").
    fn render_convert_picker(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(self.render_combobox(PickerSide::From, t, cx))
            .child(div().mt_2().text_color(t.text_muted).child("→"))
            .child(self.render_combobox(PickerSide::To, t, cx))
    }

    fn picker_state(&self, side: PickerSide) -> &ComboboxState {
        match side {
            PickerSide::From => &self.picker_from,
            PickerSide::To => &self.picker_to,
        }
    }

    fn picker_state_mut(&mut self, side: PickerSide) -> &mut ComboboxState {
        match side {
            PickerSide::From => &mut self.picker_from,
            PickerSide::To => &mut self.picker_to,
        }
    }

    /// All options for one side, as (label, tool_id) pairs. The To side
    /// depends on the From selection; outputs are deduped (first tool
    /// wins) and sorted via BTreeMap.
    fn picker_options(&self, side: PickerSide) -> Vec<(String, Option<&'static str>)> {
        match side {
            PickerSide::From => formatshift_appmodel::converter_input_formats()
                .iter()
                .map(|f| (f.to_string(), None))
                .collect(),
            PickerSide::To => {
                let Some(input) = &self.picker_from.selected else {
                    return Vec::new();
                };
                let mut by_output: BTreeMap<&str, &'static str> = BTreeMap::new();
                for (output, tool_id) in formatshift_appmodel::converter_outputs(input) {
                    by_output.entry(output).or_insert(tool_id);
                }
                by_output
                    .into_iter()
                    .map(|(output, tool_id)| (output.to_string(), Some(tool_id)))
                    .collect()
            }
        }
    }

    /// Options filtered by the side's current query (case-insensitive
    /// substring).
    fn picker_filtered(&self, side: PickerSide) -> Vec<(String, Option<&'static str>)> {
        let query = self.picker_state(side).query.to_lowercase();
        self.picker_options(side)
            .into_iter()
            .filter(|(label, _)| label.to_lowercase().contains(&query))
            .collect()
    }

    fn picker_select(&mut self, side: PickerSide, label: &str, tool_id: Option<&'static str>) {
        match side {
            PickerSide::From => {
                self.picker_from.selected = Some(label.to_string());
                self.picker_from.query = label.to_string();
                self.picker_from.open = false;
                // The To dropdown depends on From: reset it.
                self.picker_to.selected = None;
                self.picker_to.query.clear();
                self.picker_to.open = false;
                self.picker_to.highlight = 0;
            }
            PickerSide::To => {
                self.picker_to.selected = Some(label.to_string());
                self.picker_to.query = label.to_string();
                self.picker_to.open = false;
                if let Some(id) = tool_id {
                    self.model.set_category(None);
                    self.model.select_tool(Some(id));
                }
            }
        }
    }

    /// Keyboard contract for the picker fields: printable characters
    /// filter (and open the list), Backspace edits, Up/Down move the
    /// highlight, Enter selects, Escape closes. Unhandled keys propagate.
    fn handle_picker_key(
        &mut self,
        side: PickerSide,
        ev: &KeyDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.keystroke.modifiers.control || ev.keystroke.modifiers.alt {
            cx.propagate();
            return;
        }
        let enabled = match side {
            PickerSide::From => true,
            PickerSide::To => self.picker_from.selected.is_some(),
        };
        if !enabled {
            cx.propagate();
            return;
        }
        let key = ev.keystroke.key.as_str();
        let filtered = self.picker_filtered(side);
        let mut selection: Option<(String, Option<&'static str>)> = None;
        {
            let state = self.picker_state_mut(side);
            match key {
                "down" => {
                    state.open = true;
                    if !filtered.is_empty() {
                        state.highlight = (state.highlight + 1).min(filtered.len() - 1);
                    }
                }
                "up" => {
                    state.highlight = state.highlight.saturating_sub(1);
                }
                "enter" => {
                    if let Some((label, tool_id)) = filtered.get(state.highlight) {
                        selection = Some((label.clone(), *tool_id));
                    }
                }
                "escape" => {
                    state.open = false;
                }
                "backspace" => {
                    state.query.pop();
                    state.open = true;
                    state.highlight = 0;
                }
                _ => {
                    let typed = ev.keystroke.key_char.clone();
                    match typed {
                        Some(ch)
                            if !ch.is_empty()
                                && ch.chars().all(|c| c.is_ascii_alphanumeric()) =>
                        {
                            state.query.push_str(&ch);
                            state.open = true;
                            state.highlight = 0;
                        }
                        _ => {
                            cx.propagate();
                            return;
                        }
                    }
                }
            }
        }
        if let Some((label, tool_id)) = selection {
            self.picker_select(side, &label, tool_id);
        }
        cx.notify();
    }

    /// One combobox: field + (when open) the option list below it.
    fn render_combobox(
        &mut self,
        side: PickerSide,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let enabled = match side {
            PickerSide::From => true,
            PickerSide::To => self.picker_from.selected.is_some(),
        };
        let placeholder = match side {
            PickerSide::From => "From — type or pick a format",
            PickerSide::To => "To — pick a from format first",
        };
        let state = self.picker_state(side);
        let query = state.query.clone();
        let open = state.open;
        let selected = state.selected.clone();
        let handle = state.handle.clone();
        let filtered = self.picker_filtered(side);
        let highlight = state.highlight.min(filtered.len().saturating_sub(1));

        let display = if open {
            if query.is_empty() {
                placeholder.to_string()
            } else {
                query.clone()
            }
        } else if let Some(sel) = &selected {
            sel.clone()
        } else {
            placeholder.to_string()
        };
        let display_muted = (open && query.is_empty()) || (!open && selected.is_none());

        let field_handle = handle.clone();
        let field = div()
            .id(format!("picker-{}-field", side.as_str()))
            .track_focus(&handle)
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(t.surface)
            .border_1()
            .border_color(if open { t.focus_ring } else { t.border })
            .when(enabled, |d| d.cursor_pointer())
            .when(!enabled, |d| d.opacity(0.5))
            .on_click(cx.listener(move |this, _, window, cx| {
                if !enabled {
                    return;
                }
                let state = this.picker_state_mut(side);
                state.open = !state.open;
                if state.open {
                    state.query.clear();
                    state.highlight = 0;
                    window.focus(&field_handle, cx);
                }
                cx.notify();
            }))
            .on_key_down(cx.listener(move |this, ev: &KeyDownEvent, window, cx| {
                this.handle_picker_key(side, ev, window, cx);
            }))
            .child(
                div()
                    .text_sm()
                    .text_color(if display_muted { t.text_muted } else { t.text })
                    .child(display),
            )
            .child(
                gpui::svg()
                    .path("icons/chevron-down.svg")
                    .size(px(14.))
                    .text_color(t.text_muted)
                    .flex_shrink_0(),
            );

        let mut col = div().flex().flex_col().w(px(280.)).child(field);
        if open {
            let mut list = div()
                .id(format!("picker-{}-list", side.as_str()))
                .flex()
                .flex_col()
                .mt_1()
                .py_1()
                .rounded_md()
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .when(filtered.len() > 8, |d| d.h(px(260.)).overflow_y_scroll());
            if filtered.is_empty() {
                list = list.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(t.text_muted)
                        .child("No matches"),
                );
            }
            for (i, (label, tool_id)) in filtered.iter().enumerate() {
                let label = label.clone();
                let tool_id = *tool_id;
                let option_handle = handle.clone();
                list = list.child(
                    div()
                        .id(format!("picker-{}-{}", side.as_str(), label))
                        .px_3()
                        .py_2()
                        .text_sm()
                        .cursor_pointer()
                        .when(i == highlight, |d| {
                            d.bg(t.selection_soft).text_color(t.selection_text)
                        })
                        .when(i != highlight, |d| {
                            d.text_color(t.text).hover(|s| s.bg(t.surface_hover))
                        })
                        .child(div().child(label.clone()))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.picker_select(side, &label, tool_id);
                            window.focus(&option_handle, cx);
                            cx.notify();
                        })),
                );
            }
            col = col.child(list);
        }
        col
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
