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
use formatshift_core::engine::default_output_dir;
use formatshift_core::registry::find_tool;
use formatshift_core::types::{JobStatus, OptionSpec, OptionValue};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState, SliderValue};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, Sizable as _};
use gpui_kit::{
    div, prelude::*, px, Context, Entity, FontWeight, IntoElement, KeyDownEvent, Window,
};
use std::collections::HashMap;

impl AppView {
    /// Build the input/slider entities behind the non-segmented option
    /// editors (post-#20 polish), one set per tool at startup. Edits write
    /// through to the model; the engine reads the values at submit time.
    /// Text edits skip `notify` (no other UI mirrors the raw strings);
    /// slider releases notify so the value label refreshes.
    pub(crate) fn build_option_editors(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (
        HashMap<String, Entity<InputState>>,
        HashMap<String, Entity<SliderState>>,
    ) {
        let mut inputs = HashMap::new();
        let mut sliders = HashMap::new();
        for tool in formatshift_core::registry::tools() {
            for spec in tool.options {
                match spec {
                    OptionSpec::Text { id, .. } => {
                        let entity = cx.new(|cx| InputState::new(window, cx).placeholder("Auto"));
                        let tool_id = tool.id.to_string();
                        let option_id = (*id).to_string();
                        let read_back = entity.clone();
                        cx.subscribe_in(&entity, window, move |this, _, event, _, cx| {
                            if matches!(event, InputEvent::Change) {
                                let value = read_back.read(cx).value().to_string();
                                this.model.set_option(
                                    &tool_id,
                                    &option_id,
                                    OptionValue::Text(value),
                                );
                                this.schedule_resize_preview(cx);
                            }
                        })
                        .detach();
                        inputs.insert(format!("{}/{id}/value", tool.id), entity);
                    }
                    OptionSpec::TextRange { id, .. } => {
                        let from = cx.new(|cx| InputState::new(window, cx).placeholder("Start"));
                        let to = cx.new(|cx| InputState::new(window, cx).placeholder("End"));
                        let tool_id = tool.id.to_string();
                        let option_id = (*id).to_string();
                        for (field, entity) in [("from", &from), ("to", &to)] {
                            let from_read = from.clone();
                            let to_read = to.clone();
                            let tool_id = tool_id.clone();
                            let option_id = option_id.clone();
                            cx.subscribe_in(entity, window, move |this, _, event, _, cx| {
                                if matches!(event, InputEvent::Change) {
                                    let from = from_read.read(cx).value().to_string();
                                    let to = to_read.read(cx).value().to_string();
                                    this.model.set_option(
                                        &tool_id,
                                        &option_id,
                                        OptionValue::Range { from, to },
                                    );
                                    this.schedule_resize_preview(cx);
                                }
                            })
                            .detach();
                            inputs.insert(format!("{}/{id}/{field}", tool.id), entity.clone());
                        }
                    }
                    OptionSpec::Slider {
                        id,
                        min,
                        max,
                        default,
                        ..
                    } => {
                        let entity = cx.new(|_| {
                            SliderState::new()
                                .min(*min as f32)
                                .max(*max as f32)
                                .step(1.)
                                .default_value(*default as f32)
                        });
                        let tool_id = tool.id.to_string();
                        let option_id = (*id).to_string();
                        cx.subscribe_in(&entity, window, move |this, _, event, _, cx| {
                            if let SliderEvent::Release(SliderValue::Single(value)) = event {
                                this.model.set_option(
                                    &tool_id,
                                    &option_id,
                                    OptionValue::Number(*value as f64),
                                );
                                this.schedule_resize_preview(cx);
                                cx.notify();
                            }
                        })
                        .detach();
                        sliders.insert(format!("{}/{id}", tool.id), entity);
                    }
                    _ => {}
                }
            }
        }
        (inputs, sliders)
    }

    /// Phase A: compact file card for editor tools — the big drop zone
    /// moves to the workspace center pane. "Add files" stays here like
    /// the reference layout, with the staged file card below it.
    fn editor_file_card(&mut self, t: ThemeTokens, cx: &mut Context<Self>) -> impl IntoElement {
        let files = self.model.input_files();
        let add = div()
            .id("editor-add-files")
            .mx_5()
            .mb_2()
            .p_3()
            .rounded_lg()
            .border_1()
            .border_dashed()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .gap_2()
            .cursor_pointer()
            .hover(|s| s.border_color(t.text_muted))
            .child(
                gpui_kit::svg()
                    .path("icons/plus.svg")
                    .size(px(14.))
                    .text_color(t.text_muted),
            )
            .child(div().text_sm().text_color(t.text_muted).child("Add files"))
            .on_click(cx.listener(|this, _, _, cx| this.pick_input_files(cx)));
        let mut col = div().flex().flex_col().child(add);
        if let Some(first) = files.first() {
            let name = first
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let size = std::fs::metadata(first)
                .map(|m| format!("{:.1} KB", m.len() as f64 / 1024.0))
                .unwrap_or_default();
            let clear = div()
                .id("editor-clear")
                .flex_shrink_0()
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
            col = col.child(
                div()
                    .mx_5()
                    .mb_3()
                    .min_w(px(0.))
                    .p_3()
                    .rounded_lg()
                    .bg(t.surface)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .flex()
                            .flex_col()
                            .child(div().text_sm().text_ellipsis().child(name))
                            .child(div().text_xs().text_color(t.text_muted).child(size)),
                    )
                    .child(clear),
            );
        }
        col
    }

    pub(crate) fn render_detail(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let tool = self.model.selected_tool();
        let options = tool.map(|t| self.model.options_for(t));
        let t = theme::tokens(self.theme_mode);

        let content = div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .w_full()
            .min_w(px(0.))
            .when_some(tool, |d, tool| {
                // Phase A: editor tools get the workspace treatment —
                // compact file card here, drop surface in the center pane.
                let is_editor = Self::is_editor_tool(tool);
                let header = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .min_w(px(0.))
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
                // Drag-over highlight (post-#20 polish): OS file drags are
                // GPUI internal drags with an ExternalPaths payload, so the
                // zone tracks the pointer against its bounds on drag-move
                // and clears on window-level file-drop exit, drop, or the
                // first plain mouse move after the drag session ended
                // (Esc cancel).
                let drop_hover = self.drop_hover;
                let pick_zone = div()
                    .id("input-drop-zone")
                    .flex_1()
                    .p_6()
                    .rounded_lg()
                    .border_1()
                    .border_dashed()
                    .border_color(if drop_hover { t.primary } else { t.border })
                    .bg(if drop_hover {
                        t.primary.opacity(0.08)
                    } else {
                        t.bg
                    })
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .hover(|s| s.border_color(if drop_hover { t.primary } else { t.text_muted }))
                    // OS file drops arrive as GPUI drag-and-drop with an
                    // ExternalPaths payload (conversion-flow wiring).
                    .can_drop(|payload, _, _| payload.is::<gpui_kit::ExternalPaths>())
                    // GPUI 0.3's on_drag_move fires for every mouse move
                    // in the window during a drag (no hover filter in its
                    // impl), so the listener checks the pointer against
                    // the zone's bounds itself — this handles both
                    // drag-enter and drag-leave.
                    .on_drag_move::<gpui_kit::ExternalPaths>(cx.listener(
                        |this, event: &gpui_kit::DragMoveEvent<gpui_kit::ExternalPaths>, _, cx| {
                            let over = event.bounds.contains(&event.event.position);
                            if this.drop_hover != over {
                                this.drop_hover = over;
                                cx.notify();
                            }
                        },
                    ))
                    .on_file_drop_exit(cx.listener(|this, _, _, cx| {
                        if this.drop_hover {
                            this.drop_hover = false;
                            cx.notify();
                        }
                    }))
                    .on_mouse_move(
                        cx.listener(|this, event: &gpui_kit::MouseMoveEvent, _, cx| {
                            // File-drag moves carry pressed_button =
                            // Some(Left); a plain move means the drag
                            // session ended without an exit event (e.g.
                            // Esc while hovering), so clear then.
                            if this.drop_hover && event.pressed_button.is_none() {
                                this.drop_hover = false;
                                cx.notify();
                            }
                        }),
                    )
                    .on_drop::<gpui_kit::ExternalPaths>(cx.listener(
                        |this, paths: &gpui_kit::ExternalPaths, _, cx| {
                            this.drop_hover = false;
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
                    .child(
                        div()
                            .text_xs()
                            .text_color(if drop_hover { t.primary } else { t.text_muted })
                            .child(if drop_hover {
                                "Release to add"
                            } else if files.is_empty() {
                                "or click to browse"
                            } else {
                                "drop or click to replace"
                            }),
                    );
                let clear = div()
                    .id("input-clear")
                    .flex_shrink_0()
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
                let input_section = if is_editor {
                    self.editor_file_card(t, cx).into_any_element()
                } else {
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .mx_5()
                        .mb_3()
                        .child(pick_zone)
                        .when(!files.is_empty(), |d| d.child(clear))
                        .into_any_element()
                };

                let mut scroll = div()
                    .id("inspector-options")
                    .flex_1()
                    .w_full()
                    .min_w(px(0.))
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_5();
                if let Some(options) = &options {
                    // Phase A: editors group options under section headers
                    // and render TextRange specs in the workspace bottom
                    // bar instead; other tools keep the flat list.
                    let mut ordered: Vec<(&OptionSpec, Option<&str>)> = Vec::new();
                    if is_editor {
                        for (header, ids) in editor_sections(tool.id) {
                            for id in *ids {
                                if let Some(spec) = tool.options.iter().find(|s| s.id() == *id) {
                                    ordered.push((spec, Some(*header)));
                                }
                            }
                        }
                        for spec in tool.options {
                            if !ordered.iter().any(|(s, _)| s.id() == spec.id())
                                && !matches!(
                                    spec,
                                    OptionSpec::TextRange { .. } | OptionSpec::CropRect { .. }
                                )
                            {
                                ordered.push((spec, None));
                            }
                        }
                    } else {
                        for spec in tool.options {
                            ordered.push((spec, None));
                        }
                    }
                    let mut last_header: Option<&str> = None;
                    for (spec, header) in ordered {
                        if is_editor && header != last_header {
                            if let Some(h) = header {
                                scroll = scroll.child(section_header(h, t));
                            }
                            last_header = header;
                        }
                        let option_label = || {
                            div().flex_shrink_1().min_w(px(0.)).child(
                                Label::new(spec.label())
                                    .id(format!("option-label-{}", spec.id()))
                                    .text_sm(),
                            )
                        };
                        // Pill/switch specs render as one label+control row;
                        // the editor specs render as full-width blocks.
                        let row = |control: gpui_kit::AnyElement| {
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .w_full()
                                .min_w(px(0.))
                                .py_1()
                                .child(option_label())
                                .child(div().flex_shrink_0().child(control))
                        };
                        match spec {
                            OptionSpec::Segmented { choices, .. } => {
                                // Pill choice buttons; the model owns the value.
                                let current = options
                                    .get(spec.id())
                                    .and_then(|v| match v {
                                        OptionValue::Choice(c) => Some(c.clone()),
                                        _ => None,
                                    })
                                    .unwrap_or_default();
                                let mut pills = div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .w_full()
                                    .min_w(px(0.));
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
                                                this.schedule_resize_preview(cx);
                                                cx.notify();
                                            })),
                                    );
                                }
                                scroll = scroll.child(row(pills.into_any_element()));
                            }
                            OptionSpec::Toggle { .. } => {
                                let checked = options
                                    .get(spec.id())
                                    .and_then(|value| match value {
                                        OptionValue::Bool(b) => Some(*b),
                                        _ => None,
                                    })
                                    .unwrap_or(false);
                                // Controlled component: the handler writes the
                                // requested value into the model and notifies.
                                let view = cx.entity().downgrade();
                                let tool_id = tool.id;
                                let key = spec.id();
                                scroll = scroll.child(row(Switch::new(format!(
                                    "option-switch-{}",
                                    spec.id()
                                ))
                                .checked(checked)
                                .accessibility_label(spec.label())
                                .on_change(move |requested, _, cx| {
                                    let _ = view.update(cx, |this, view_cx| {
                                        this.model.set_option(
                                            tool_id,
                                            key,
                                            OptionValue::Bool(*requested),
                                        );
                                        this.schedule_resize_preview(view_cx);
                                        view_cx.notify();
                                    });
                                })
                                .into_any_element()));
                            }
                            OptionSpec::Text { id, .. } => {
                                let key = format!("{}/{id}/value", tool.id);
                                if let Some(entity) = self.option_inputs.get(&key) {
                                    scroll =
                                        scroll.child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .w_full()
                                                .py_1()
                                                .child(option_label())
                                                .child(div().w_full().child(
                                                    Input::new(entity).border_color(t.border),
                                                )),
                                        );
                                }
                            }
                            OptionSpec::TextRange { id, .. } => {
                                let from_key = format!("{}/{id}/from", tool.id);
                                let to_key = format!("{}/{id}/to", tool.id);
                                if let (Some(from), Some(to)) = (
                                    self.option_inputs.get(&from_key),
                                    self.option_inputs.get(&to_key),
                                ) {
                                    scroll = scroll.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .w_full()
                                            .py_1()
                                            .child(option_label())
                                            .child(
                                                div()
                                                    .flex()
                                                    .gap_2()
                                                    .w_full()
                                                    .child(div().flex_1().child(
                                                        Input::new(from).border_color(t.border),
                                                    ))
                                                    .child(div().flex_1().child(
                                                        Input::new(to).border_color(t.border),
                                                    )),
                                            )
                                            .child(
                                                div().text_xs().text_color(t.text_muted).child(
                                                    "Seconds or HH:MM:SS — empty = whole file",
                                                ),
                                            ),
                                    );
                                }
                            }
                            OptionSpec::Slider { id, .. } => {
                                let key = format!("{}/{id}", tool.id);
                                if let Some(entity) = self.option_sliders.get(&key) {
                                    let value = options
                                        .get(spec.id())
                                        .and_then(|v| match v {
                                            OptionValue::Number(n) => Some(format!("{n:.0}")),
                                            _ => None,
                                        })
                                        .unwrap_or_default();
                                    scroll = scroll.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .w_full()
                                            .py_1()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(option_label())
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(t.text_muted)
                                                            .child(value),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .w_full()
                                                    .px_1()
                                                    .child(Slider::new(entity).horizontal()),
                                            ),
                                    );
                                }
                            }
                            OptionSpec::AspectRatio {
                                id,
                                ratios,
                                modes,
                                default_ratio,
                                default_mode,
                                ..
                            } => {
                                let (current_ratio, current_mode) = options
                                    .get(*id)
                                    .and_then(|v| match v {
                                        OptionValue::Aspect { ratio, mode } => {
                                            Some((ratio.clone(), *mode))
                                        }
                                        _ => None,
                                    })
                                    .unwrap_or_else(|| {
                                        ((*default_ratio).to_string(), *default_mode)
                                    });
                                let tool_id = tool.id;
                                let key = *id;
                                let mut ratio_pills = div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_1()
                                    .w_full()
                                    .min_w(px(0.));
                                for (value, label) in ratios.iter() {
                                    let selected = *value == current_ratio;
                                    let ratio = (*value).to_string();
                                    let mode = current_mode;
                                    ratio_pills = ratio_pills.child(
                                        div()
                                            .id(format!("option-{id}-{value}"))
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
                                                    OptionValue::Aspect {
                                                        ratio: ratio.clone(),
                                                        mode,
                                                    },
                                                );
                                                this.schedule_resize_preview(cx);
                                                cx.notify();
                                            })),
                                    );
                                }
                                let mut block = div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .w_full()
                                    .py_1()
                                    .child(option_label())
                                    .child(ratio_pills);
                                // Fill mode only matters once a ratio is picked.
                                if current_ratio != "original" {
                                    let mut mode_pills = div()
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .gap_1()
                                        .w_full()
                                        .min_w(px(0.));
                                    for mode in modes.iter() {
                                        let selected = *mode == current_mode;
                                        let ratio = current_ratio.clone();
                                        let mode_value = *mode;
                                        mode_pills = mode_pills.child(
                                            div()
                                                .id(format!("option-{id}-mode-{}", mode.label()))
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
                                                .child(mode.label())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.model.set_option(
                                                        tool_id,
                                                        key,
                                                        OptionValue::Aspect {
                                                            ratio: ratio.clone(),
                                                            mode: mode_value,
                                                        },
                                                    );
                                                    this.schedule_resize_preview(cx);
                                                    cx.notify();
                                                })),
                                        );
                                    }
                                    block = block.child(mode_pills);
                                }
                                scroll = scroll.child(block);
                            }
                            // CropRect is manipulated via drag handles in the
                            // editor workspace overlay, never rendered here.
                            OptionSpec::CropRect { .. } => {}
                        }
                    }
                }

                // Output destination: user-chosen folder or the pure default
                // path. Issue #26: rendering must stay pure — writability is
                // validated at submit time, never here.
                let dir = self
                    .model
                    .output_dir()
                    .cloned()
                    .unwrap_or_else(|| default_output_dir(tool));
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
                            .min_w(px(0.))
                            .text_sm()
                            .text_ellipsis()
                            .text_color(t.text_muted)
                            .child(dir_name)
                            .tooltip(tooltip(dir.display().to_string())),
                    )
                    .child(
                        div()
                            .id("output-change")
                            // Issue #30: keyboard-operable link — own tab
                            // stop, Enter/Space activate, visible focus.
                            .track_focus(&self.change_focus)
                            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                                    cx.stop_propagation();
                                    this.pick_output_dir(cx);
                                }
                            }))
                            .text_xs()
                            .text_color(t.primary)
                            .cursor_pointer()
                            .hover(|s| s.underline())
                            .focus(|s| s.underline())
                            .child("Change")
                            .on_click(cx.listener(|this, _, _, cx| this.pick_output_dir(cx))),
                    );

                // Recent jobs across tools, newest first (max 3 shown).
                let jobs = self.model.recent_jobs(3);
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
                    for job in jobs {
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
                        .label(if is_editor { "Export" } else { "Convert" })
                        .w_full()
                        .large()
                        .disabled(!can_convert)
                        // Issue #30: explicit focus handle so the button
                        // is a stable, testable tab stop (Kit buttons are
                        // Enter/Space-activatable natively).
                        .track_focus(&self.convert_focus)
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
/// Phase A: option section grouping for editor tools (header, option ids).
/// Options not listed render after the sections without a header.
fn editor_sections(tool_id: &str) -> &'static [(&'static str, &'static [&'static str])] {
    match tool_id {
        "video-editor" => &[
            ("Shape", &["aspect"]),
            ("Sound", &["mute"]),
            ("Quality", &["quality"]),
            ("Resolution", &["resolution"]),
        ],
        "audio-cropper" => &[("Fade", &["fade_in", "fade_out"]), ("Save as", &["format"])],
        "image-resizer" => &[
            ("Size", &["scale", "width", "height", "keep_aspect"]),
            ("Shape", &["aspect"]),
            ("Method", &["upscale"]),
        ],
        "video-to-frames" => &[("Frames", &["interval"]), ("Output", &["output"])],
        _ => &[],
    }
}

fn section_header(label: &str, t: ThemeTokens) -> impl IntoElement {
    div()
        .pt_3()
        .pb_1()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.text_muted)
        .child(label.to_uppercase())
}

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
    // Issue #26: output-folder fallback warning, captured at submit time.
    if let Some(warning) = &job.output_warning {
        row = row.child(
            div()
                .text_xs()
                .text_color(t.text_muted)
                .child(warning.clone()),
        );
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
