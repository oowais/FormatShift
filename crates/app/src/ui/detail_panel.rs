//! Right detail panel: selected tool's title, formats, option summary,
//! and the Convert button placeholder.

use crate::AppView;
use crate::ui::theme;
use formatshift_core::types::OptionValue;
use gpui::{Context, FontWeight, IntoElement, div, prelude::*, px};

impl AppView {
    pub(crate) fn render_detail(&mut self, _cx: &mut Context<Self>) -> impl IntoElement {
        let tool = self.model.selected_tool();
        let options = tool.map(|t| self.model.options_for(t));

        div()
            .flex()
            .flex_col()
            .w(px(380.))
            .h_full()
            .bg(theme::surface())
            .border_l_1()
            .border_color(theme::border())
            .p_5()
            .gap_4()
            .when(tool.is_none(), |d| {
                d.child(
                    div()
                        .text_color(theme::text_muted())
                        .child("Select a tool to see its options."),
                )
            })
            .when_some(tool, |d, tool| {
                let mut panel = d
                    .child(
                        div()
                            .text_xl()
                            .font_weight(FontWeight::BOLD)
                            .child(tool.title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme::text_muted())
                            .child(tool.description),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme::text_muted())
                            .child(format!(
                                "{} → .{}",
                                tool.input_formats.join(", "),
                                tool.output_format
                            )),
                    );

                if let Some(options) = &options {
                    for spec in tool.options {
                        let value = options
                            .get(spec.id())
                            .map(option_value_text)
                            .unwrap_or_default();
                        panel = panel.child(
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
                                        .text_color(theme::text_muted())
                                        .child(value),
                                ),
                        );
                    }
                }

                panel.child(
                    div()
                        .id("convert")
                        .w_full()
                        .py_3()
                        .mt_4()
                        .rounded_md()
                        .bg(theme::accent())
                        .text_color(theme::text())
                        .text_center()
                        .font_weight(FontWeight::BOLD)
                        // File picking + job submission wiring lands in the
                        // next iteration; shown disabled until then.
                        .opacity(0.5)
                        .child("Convert"),
                )
            })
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
