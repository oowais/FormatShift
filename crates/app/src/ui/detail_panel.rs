//! Right inspector: rendered only while a tool is selected (the shell
//! guards visibility), 400px wide by default and drag-resizable within
//! 320–480px via the shell's Kit ResizablePanelGroup.
//!
//! Sections, top to bottom: tool header, input picker (native dialog),
//! options, output destination, recent jobs, and a sticky footer with
//! the primary Convert button. File picking, output destination and job
//! submission are wired to the engine (conversion-flow iteration); all
//! state lives in the model, the engine is owned by the view.

use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use crate::ui::tooltip::tooltip;
use crate::AppView;
use formatshift_appmodel::JobView;
use formatshift_core::engine::resolve_output_dir;
use formatshift_core::registry::find_tool;
use formatshift_core::types::{JobStatus, OptionSpec, OptionValue};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::label::Label;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{div, prelude::*, px, Context, FontWeight, IntoElement};
use std::path::PathBuf;

impl AppView {
    pub(crate) fn render_detail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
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
                    .child(div().text_xs().text_color(t.text_muted).child(format!(
                        "{} → .{}",
                        tool.input_formats.join(", "),
                        tool.output_format
                    )));

                // Input picker: native dialog on click; staged file names.
                let files = self.model.input_files();
                let format = tool
                    .input_formats
                    .first()
                    .map(|f| f.to_uppercase())
                    .unwrap_or_default();
                let file_summary = if files.is_empty() {
                    format!(
                        "Drop {format} file{} here",
                        if tool.accepts_multi_input() { "s" } else { "" }
                    )
                } else {
                    let first = files[0]
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if files.len() > 1 {
                        format!("{first} +{} more", files.len() - 1)
                    } else {
                        first
                    }
                };
                let pick_zone =
                    div()
                        .id("input-drop-zone")
                        .flex_1()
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
                        .cursor_pointer()
                        .hover(|s| s.border_color(t.text_muted))
                        // OS file drops arrive as GPUI drag-and-drop with an
                        // ExternalPaths payload (conversion-flow wiring).
                        .can_drop(|payload, _, _| payload.is::<gpui_kit::ExternalPaths>())
                        .on_drop::<gpui_kit::ExternalPaths>(cx.listener(
                            |this, paths: &gpui_kit::ExternalPaths, _, cx| {
                                this.stage_dropped_files(paths.paths().to_vec(), cx);
                            },
                        ))
                        .on_click(cx.listener(|this, _, _, cx| this.pick_input_files(cx)))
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
                                    gpui_kit::svg()
                                        .path("icons/plus.svg")
                                        .size(px(18.))
                                        .text_color(t.text_muted),
                                ),
                        )
                        .child(div().text_sm().text_color(t.text).child(file_summary))
                        .child(div().text_xs().text_color(t.text_muted).child(
                            if files.is_empty() {
                                "or click to browse"
                            } else {
                                "drop or click to replace"
                            },
                        ));
                let clear = div()
                    .id("input-clear")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .text_color(t.text_muted)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                    .child("Clear")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.model.clear_input_files();
                        cx.notify();
                    }));
                let input_section = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .mx_5()
                    .mb_3()
                    .child(pick_zone)
                    .when(!files.is_empty(), |d| d.child(clear));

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
                        let mut row = div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .w_full()
                            .py_1()
                            .child(
                                Label::new(spec.label())
                                    .id(format!("option-label-{}", spec.id()))
                                    .text_sm(),
                            );
                        if let OptionSpec::Segmented { choices, .. } = spec {
                            // Pill choice buttons; the model owns the value.
                            let current = options
                                .get(spec.id())
                                .and_then(|v| match v {
                                    OptionValue::Choice(c) => Some(c.clone()),
                                    _ => None,
                                })
                                .unwrap_or_default();
                            let mut pills = div().flex().items_center().gap_1();
                            for (value, label) in choices.iter() {
                                let selected = *value == current;
                                let tool_id = tool.id;
                                let key = spec.id();
                                let value = *value;
                                pills = pills.child(
                                    div()
                                        .id(format!("option-{}-{value}", spec.id()))
                                        .px_2()
                                        .py_1()
                                        .rounded_md()
                                        .text_xs()
                                        .cursor_pointer()
                                        .when(selected, |d| {
                                            d.bg(t.primary).text_color(t.on_primary)
                                        })
                                        .when(!selected, |d| {
                                            d.bg(t.surface_hover).text_color(t.text_muted)
                                        })
                                        .child(*label)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.model.set_option(
                                                tool_id,
                                                key,
                                                OptionValue::Choice(value.to_string()),
                                            );
                                            cx.notify();
                                        })),
                                );
                            }
                            row = row.child(pills);
                        } else {
                            let bool_value = options.get(spec.id()).and_then(|value| match value {
                                OptionValue::Bool(b) => Some(*b),
                                _ => None,
                            });
                            if let Some(checked) = bool_value {
                                // Controlled component: the handler writes the
                                // requested value into the model and notifies.
                                let view = cx.entity().downgrade();
                                let tool_id = tool.id;
                                let key = spec.id();
                                row = row.child(
                                    Switch::new(format!("option-switch-{}", spec.id()))
                                        .checked(checked)
                                        .accessibility_label(spec.label())
                                        .on_change(move |requested, _, cx| {
                                            let _ = view.update(cx, |this, view_cx| {
                                                this.model.set_option(
                                                    tool_id,
                                                    key,
                                                    OptionValue::Bool(*requested),
                                                );
                                                view_cx.notify();
                                            });
                                        }),
                                );
                            } else {
                                let value = options
                                    .get(spec.id())
                                    .map(option_value_text)
                                    .unwrap_or_default();
                                row = row
                                    .child(div().text_sm().text_color(t.text_muted).child(value));
                            }
                        }
                        scroll = scroll.child(row);
                    }
                }

                // Output destination: resolved default or user-chosen folder.
                let dir = resolve_output_dir(self.model.output_dir().map(|p| p.as_path()), tool)
                    .map(|(dir, _warning)| dir)
                    .unwrap_or_else(|_| PathBuf::from("Choose output folder"));
                let dir_name = dir
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| dir.display().to_string());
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
                        gpui_kit::svg()
                            .path("icons/folder.svg")
                            .size(px(16.))
                            .text_color(t.text_muted),
                    )
                    .child(
                        div()
                            .id("output-dir-name")
                            .flex_1()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(dir_name)
                            .tooltip(tooltip(dir.display().to_string())),
                    )
                    .child(
                        div()
                            .id("output-change")
                            .text_xs()
                            .text_color(t.primary)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .child("Change")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_output_dir(cx))),
                    );

                // Recent jobs across tools, newest first (max 3 shown).
                let jobs = self.model.jobs();
                let mut jobs_section = div();
                if !jobs.is_empty() {
                    let mut list = div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .px_5()
                        .py_3()
                        .border_t_1()
                        .border_color(t.border);
                    for job in jobs.iter().rev().take(3) {
                        list = list.child(job_row(job, t, cx));
                    }
                    jobs_section = list;
                }

                let error_row = self.model.submit_error().map(|err| {
                    div()
                        .px_5()
                        .pb_2()
                        .text_xs()
                        .text_color(t.error)
                        .child(err.to_string())
                });

                // Sticky footer: Convert stays visible at any height.
                let can_convert = !self.model.input_files().is_empty();
                let view = cx.entity().downgrade();
                let footer = div().border_t_1().border_color(t.border).p_4().child(
                    Button::new("convert")
                        .primary()
                        .label("Convert")
                        .w_full()
                        .large()
                        .disabled(!can_convert)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, view_cx| this.submit_jobs(view_cx));
                        }),
                );

                d.child(header)
                    .child(input_section)
                    .child(scroll)
                    .child(output_row)
                    .child(jobs_section)
                    .children(error_row)
                    .child(footer)
            });

        div().flex().w_full().h_full().bg(t.surface).child(content)
    }
}

/// One recent-job row: tool, status, error, and contextual actions.
fn job_row(job: &JobView, t: ThemeTokens, cx: &mut Context<AppView>) -> impl IntoElement {
    let tool_title = find_tool(&job.tool_id)
        .map(|tool| tool.title.to_string())
        .unwrap_or_else(|| job.tool_id.clone());
    let (status_text, status_color) = match job.status {
        JobStatus::Queued => ("Queued".to_string(), t.text_muted),
        JobStatus::Running => (
            format!("{}%", (job.progress * 100.0).round() as u32),
            t.primary,
        ),
        JobStatus::Done => ("Done".to_string(), t.ok),
        JobStatus::Failed => ("Failed".to_string(), t.error),
        JobStatus::Cancelled => ("Cancelled".to_string(), t.text_muted),
    };

    let mut row = div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .child(div().text_xs().text_color(t.text).child(tool_title))
            .child(div().text_xs().text_color(status_color).child(status_text)),
    );
    if let Some(error) = &job.error {
        row = row.child(div().text_xs().text_color(t.error).child(error.clone()));
    }

    let mut actions = div().flex().items_center().gap_3();
    if matches!(job.status, JobStatus::Queued | JobStatus::Running) {
        let id = job.id;
        actions = actions.child(
            div()
                .id(format!("job-cancel-{id}"))
                .text_xs()
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|s| s.text_color(t.error))
                .child("Cancel")
                .on_click(cx.listener(move |this, _, _, cx| this.cancel_job(id, cx))),
        );
    }
    if job.status == JobStatus::Done {
        if let Some(output) = &job.output {
            let reveal = output.clone();
            actions = actions.child(
                div()
                    .id(format!("job-reveal-{}", job.id))
                    .text_xs()
                    .text_color(t.primary)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child("Reveal")
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
            );
            let open = output.clone();
            actions = actions.child(
                div()
                    .id(format!("job-open-{}", job.id))
                    .text_xs()
                    .text_color(t.primary)
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child("Open")
                    .on_click(move |_, _, cx| cx.open_with_system(&open)),
            );
        }
    }
    row.child(actions)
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
