//! Right inspector (issue #20 item 6): rendered only while a tool is
//! selected (the shell guards visibility), 400px wide by default and
//! drag-resizable within 320–480px. Since issue #20 item 11 the width
//! and the drag handle come from the shell's Kit ResizablePanelGroup,
//! not from this view; the panel root fills the space it is given.
//! A sticky footer holds the primary Convert button so it stays visible
//! at any window height.
//!
//! Sections (header / options / footer) are in place; the input drop
//! zone and output-destination rows arrive with the file-picking and
//! job-submission wiring iteration.

use crate::AppView;
use crate::ui::theme;
use formatshift_core::types::OptionValue;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*};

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

                // Sticky footer: Convert stays visible at any height.
                let footer = div()
                    .border_t_1()
                    .border_color(t.border)
                    .p_4()
                    .child(
                        div()
                            .id("convert")
                            .w_full()
                            .py_3()
                            .rounded_md()
                            .bg(t.primary)
                            .text_color(t.on_primary)
                            .text_center()
                            .font_weight(FontWeight::BOLD)
                            // File picking + job submission wiring lands in
                            // a later iteration; shown disabled until then.
                            .opacity(0.5)
                            .child("Convert"),
                    );

                d.child(header).child(scroll).child(footer)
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
