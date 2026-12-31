//! Right inspector (issue #20 item 6): rendered only while a tool is
//! selected (the shell guards visibility), 400px wide by default and
//! drag-resizable within 320–480px. Since issue #20 item 11 the width
//! and the drag handle come from the shell's Kit ResizablePanelGroup,
//! not from this view; the panel root fills the space it is given.
//! A sticky footer holds the primary Convert button so it stays visible
//! at any window height.
//!
//! Sections, top to bottom (issue #20 item 6): tool header, input drop
//! zone, options, output destination, and a sticky footer holding the
//! primary Convert button so it stays visible at any window height.
//! The drop zone and output destination are visible placeholders
//! (dashed, muted, marked as coming) until the file-picking and
//! job-submission wiring iteration, per maintainer choice.

use crate::AppView;
use crate::ui::theme;
use formatshift_core::types::OptionValue;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Sizable as _};

use crate::ui::tooltip::tooltip;

impl AppView {
    pub(crate) fn render_detail(&mut self, _cx: &mut Context<Self>) -> impl IntoElement {
        let tool = self.model.selected_tool();
        let options = tool.map(|t| self.model.options_for(t));
        let t = theme::tokens(self.theme_mode);

        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .when_some(tool, |d, tool| {
                let header = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_5()
                    .pt_5()
                    .pb_3()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::BOLD)
                            .child(tool.title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(tool.description),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(format!(
                                "{} → .{}",
                                tool.input_formats.join(", "),
                                tool.output_format
                            )),
                    );

                // Input drop zone (issue #20 item 6): placeholder until
                // the file-picking wiring iteration — dashed and muted,
                // marked as coming per maintainer choice.
                let format = tool
                    .input_formats
                    .first()
                    .map(|f| f.to_uppercase())
                    .unwrap_or_default();
                let drop_zone = div()
                    .id("input-drop-zone")
                    .mx_5()
                    .mb_3()
                    .p_6()
                    .rounded_lg()
                    .border_1()
                    .border_dashed()
                    .border_color(t.border)
                    .bg(t.bg)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .opacity(0.7)
                    .tooltip(tooltip(
                        "File picking — planned, not implemented yet".to_string(),
                        t,
                    ))
                    .child(
                        div()
                            .size(px(40.))
                            .rounded_full()
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                gpui::svg()
                                    .path("icons/plus.svg")
                                    .size(px(18.))
                                    .text_color(t.text_muted),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text)
                            .child(format!("Drop {format} files here")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child("or click to choose them"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child("File picking — coming in a later iteration"),
                    );

                let mut scroll = div()
                    .id("inspector-options")
                    .flex_1()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_5();
                if let Some(options) = &options {
                    for spec in tool.options {
                        let value = options
                            .get(spec.id())
                            .map(option_value_text)
                            .unwrap_or_default();
                        scroll = scroll.child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .w_full()
                                .py_1()
                                .child(div().text_sm().child(spec.label().to_string()))
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(t.text_muted)
                                        .child(value),
                                ),
                        );
                    }
                }

                // Output destination (issue #20 item 6): placeholder
                // until the file-picking wiring iteration.
                let output_row = div()
                    .id("output-destination")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(t.border)
                    .child(
                        gpui::svg()
                            .path("icons/folder.svg")
                            .size(px(16.))
                            .text_color(t.text_muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child("Save to same folder as input"),
                    )
                    .child(
                        div()
                            .id("output-change")
                            .text_xs()
                            .text_color(t.text_muted)
                            .opacity(0.5)
                            .tooltip(tooltip(
                                "Output destination — planned, not implemented yet".to_string(),
                                t,
                            ))
                            .child("Change"),
                    );

                // Sticky footer: Convert stays visible at any height.
                // Issue #20 item 12b: Kit Button, primary variant.
                let footer = div()
                    .border_t_1()
                    .border_color(t.border)
                    .p_4()
                    .child(
                        Button::new("convert")
                            .primary()
                            .label("Convert")
                            .w_full()
                            .large()
                            // File picking + job submission wiring lands in
                            // a later iteration; shown disabled until then.
                            .disabled(true),
                    );

                d.child(header)
                    .child(drop_zone)
                    .child(scroll)
                    .child(output_row)
                    .child(footer)
            });

        div()
            .flex()
            .w_full()
            .h_full()
            .bg(t.surface)
            .child(content)
    }
}

fn option_value_text(value: &OptionValue) -> String {
    match value {
        OptionValue::Text(s) | OptionValue::Choice(s) => s.clone(),
        OptionValue::Number(n) => format!("{n}"),
        OptionValue::Bool(b) => {
            if *b {
                "On".to_string()
            } else {
                "Off".to_string()
            }
        }
        OptionValue::Range { from, to } => format!("{from} – {to}"),
        OptionValue::Aspect { ratio, mode } => format!("{ratio} ({})", mode.label()),
    }
}
