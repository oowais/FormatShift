//! Right inspector (issue #20 item 6): rendered only while a tool is
//! selected (the shell guards visibility), 400px wide by default,
//! drag-resizable within 320–480px via the left-edge handle, with a
//! sticky footer holding the primary Convert button so it stays visible
//! at any window height.
//!
//! Sections (header / options / footer) are in place; the input drop
//! zone and output-destination rows arrive with the file-picking and
//! job-submission wiring iteration.

use crate::AppView;
use crate::ui::theme;
use crate::ui::tooltip::tooltip;
use formatshift_core::types::OptionValue;
use gpui::{
    Context, FontWeight, IntoElement, MouseButton, MouseMoveEvent, div, prelude::*, px,
};

impl AppView {
    pub(crate) fn render_detail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tool = self.model.selected_tool();
        let options = tool.map(|t| self.model.options_for(t));
        let t = theme::tokens(self.theme_mode);
        let width = self.inspector_width;

        // Left-edge drag handle. GPUI 0.3 exposes no pointer-capture API
        // to view code, so the handle follows the cursor: the width is
        // driven by the mouse x, keeping the cursor over the handle
        // during the drag. Very fast flicks can outrun re-render and
        // stall the drag; moving back over the handle resumes it.
        let handle = div()
            .id("inspector-resize")
            .w(px(10.))
            .h_full()
            .cursor_col_resize()
            .hover(|s| s.bg(t.surface_hover))
            .tooltip(tooltip("Drag to resize".to_string(), t))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if ev.pressed_button != Some(MouseButton::Left) {
                    return;
                }
                let width = f32::from(window.viewport_size().width) - f32::from(ev.position.x);
                this.inspector_width = width.clamp(320.0, 480.0);
                cx.notify();
            }))
            // Drag end: persist the chosen width (issue #20 item 7).
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| {
                this.persist_ui_prefs();
            }));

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
            .w(px(width))
            .h_full()
            .bg(t.surface)
            .border_l_1()
            .border_color(t.border)
            .child(handle)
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
