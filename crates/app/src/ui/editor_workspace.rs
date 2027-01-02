//! Editor workspace (phase A of the editor redesign): when an editor tool
//! (video editor, audio cropper, image resizer) is selected, the center
//! pane becomes a dedicated workspace instead of the tool grid — top bar
//! with back navigation and file info, a large preview surface (media
//! previews land in phase B), and a bottom bar hosting the trim range
//! inputs. The right inspector keeps the file card and grouped options.

use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use crate::AppView;
use formatshift_core::types::ToolKind;
use gpui_kit::component::input::Input;
use gpui_kit::{div, prelude::*, px, Context, FontWeight, IntoElement};

/// Phase B preview payloads from the background loader.
enum PreviewData {
    Poster(std::path::PathBuf),
    Wave(Vec<f32>),
}

impl AppView {
    /// True for tools that get the dedicated workspace center pane.
    pub(crate) fn is_editor_tool(tool: &formatshift_core::types::Tool) -> bool {
        matches!(tool.kind, ToolKind::Editor)
    }

    /// Kick off background preview generation for the staged file.
    /// Called from the staging hooks (picker + drop), never from render —
    /// render only displays data whose `preview_loaded_for` matches the
    /// current staging, so stale results never show.
    pub(crate) fn load_editor_preview(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        if !Self::is_editor_tool(tool) {
            return;
        }
        let Some(input) = self.model.input_files().first().cloned() else {
            return;
        };
        let tool_id = tool.id;
        if tool_id == "image-resizer" {
            // Rendered directly from the file by the img element.
            self.preview_loaded_for = Some(input);
            return;
        }
        self.preview_generation += 1;
        let generation = self.preview_generation;
        self.preview_loaded_for = Some(input.clone());
        self.preview_poster = None;
        self.waveform_peaks = Vec::new();
        self.preview_loading = true;
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_executor()
                .spawn(async move {
                    let rt = formatshift_core::runtime::resolve_any().ok()?;
                    match tool_id {
                        "video-editor" => {
                            let out = std::env::temp_dir().join(format!(
                                "formatshift-poster-{}-{generation}.png",
                                std::process::id()
                            ));
                            formatshift_core::ffmpeg::poster_frame(&rt.bin, &input, &out, 1.0)
                                .ok()?;
                            Some(PreviewData::Poster(out))
                        }
                        "audio-cropper" => {
                            let peaks =
                                formatshift_core::ffmpeg::audio_peaks(&rt.bin, &input, 240).ok()?;
                            Some(PreviewData::Wave(peaks))
                        }
                        _ => None,
                    }
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                // A newer load superseded this one — drop the result.
                if view.preview_generation != generation {
                    return;
                }
                view.preview_loading = false;
                match data {
                    Some(PreviewData::Poster(path)) => {
                        if let Some(old) = view.preview_poster.take() {
                            let _ = std::fs::remove_file(old);
                        }
                        view.preview_poster = Some(path);
                    }
                    Some(PreviewData::Wave(peaks)) => view.waveform_peaks = peaks,
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn render_editor_workspace(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let tool = self.model.selected_tool();
        let files = self.model.input_files();
        let file_name = files
            .first()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned());
        let file_size = files
            .first()
            .and_then(|p| std::fs::metadata(p).ok())
            .map(|m| format!("{:.1} KB", m.len() as f64 / 1024.0));

        // Top bar: back navigation, file name, format info.
        let back = div()
            .id("workspace-back")
            .flex_shrink_0()
            .px_3()
            .py_1()
            .rounded_full()
            .bg(t.surface_hover)
            .text_xs()
            .text_color(t.text_muted)
            .cursor_pointer()
            .hover(|s| s.text_color(t.text))
            .child("← All tools")
            .on_click(cx.listener(|this, _, _, cx| {
                this.model.select_tool(None);
                cx.notify();
            }));
        let top_bar =
            div()
                .flex()
                .items_center()
                .gap_3()
                .w_full()
                .min_w(px(0.))
                .px_5()
                .py_3()
                .border_b_1()
                .border_color(t.border)
                .child(back)
                .child(
                    div()
                        .text_sm()
                        .min_w(px(0.))
                        .text_ellipsis()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(file_name.clone().unwrap_or_else(|| {
                            tool.map(|t| t.title.to_string()).unwrap_or_default()
                        })),
                )
                .child(div().flex_1().min_w(px(0.)))
                .child(
                    div()
                        .text_xs()
                        .min_w(px(0.))
                        .flex_shrink_1()
                        .text_ellipsis()
                        .text_color(t.text_muted)
                        .child(match (tool, &file_size) {
                            (Some(tool), Some(size)) => format!(
                                "{} · {} → .{}",
                                size,
                                tool.input_formats.join(", ").to_uppercase(),
                                tool.output_format
                            ),
                            (Some(tool), None) => format!(
                                "{} → .{}",
                                tool.input_formats.join(", ").to_uppercase(),
                                tool.output_format
                            ),
                            (None, _) => String::new(),
                        }),
                );

        // Preview surface: drop zone when empty, file card when staged.
        // Media previews (poster frame, waveform, compare view) land in
        // phase B; the surface already owns the full center space.
        let drop_hover = self.drop_hover;
        let surface_inner = if files.is_empty() {
            div()
                .id("workspace-drop-zone")
                .flex_1()
                .w_full()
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
                .justify_center()
                .gap_2()
                .cursor_pointer()
                .can_drop(|payload, _, _| payload.is::<gpui_kit::ExternalPaths>())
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
                        .size(px(48.))
                        .rounded_full()
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            gpui_kit::svg()
                                .path("icons/plus.svg")
                                .size(px(20.))
                                .text_color(t.text_muted),
                        ),
                )
                .child(div().text_sm().text_color(t.text).child("Drop a file here"))
                .child(
                    div()
                        .text_xs()
                        .text_color(if drop_hover { t.primary } else { t.text_muted })
                        .child(if drop_hover {
                            "Release to add"
                        } else {
                            "or click to browse"
                        }),
                )
                .into_any_element()
        } else {
            let input = files.first().cloned().unwrap_or_default();
            let tool_id = tool.map(|t| t.id).unwrap_or("");
            self.render_staged_preview(tool_id, &input, t)
        };
        let surface = div()
            .flex_1()
            .w_full()
            .p_6()
            .flex()
            .flex_col()
            .child(surface_inner);

        // Bottom bar: trim range inputs for tools that have one (wired to
        // the same option entities the inspector used), scale summary for
        // the image resizer.
        let bottom_bar = match tool.map(|t| t.id) {
            Some(id @ ("video-editor" | "audio-cropper")) => {
                let range_id = if id == "video-editor" {
                    "trim"
                } else {
                    "segment"
                };
                let from_key = format!("{id}/{range_id}/from");
                let to_key = format!("{id}/{range_id}/to");
                let from = self.option_inputs.get(&from_key);
                let to = self.option_inputs.get(&to_key);
                let mut bar = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .min_w(px(0.))
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(t.border);
                if let (Some(from), Some(to)) = (from, to) {
                    bar = bar
                        .child(div().text_xs().text_color(t.text_muted).child("From"))
                        .child(
                            div()
                                .w(px(120.))
                                .flex_shrink_0()
                                .child(Input::new(from).border_color(t.border)),
                        )
                        .child(div().text_xs().text_color(t.text_muted).child("To"))
                        .child(
                            div()
                                .w(px(120.))
                                .flex_shrink_0()
                                .child(Input::new(to).border_color(t.border)),
                        )
                        .child(div().flex_1().min_w(px(0.)))
                        .child(
                            div()
                                .text_xs()
                                .min_w(px(0.))
                                .flex_shrink_1()
                                .text_ellipsis()
                                .text_color(t.text_muted)
                                .child("empty = whole file"),
                        );
                }
                bar.into_any_element()
            }
            Some("image-resizer") => {
                let options = tool.map(|t| self.model.options_for(t));
                let scale = options
                    .as_ref()
                    .and_then(|o| o.get("scale"))
                    .and_then(|v| match v {
                        formatshift_core::types::OptionValue::Number(n) => Some(*n),
                        _ => None,
                    })
                    .unwrap_or(100.0);
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .border_t_1()
                    .border_color(t.border)
                    .child(div().text_xs().text_color(t.text_muted).child("Scale"))
                    .child(div().text_xs().child(format!("{scale:.0}%")))
                    .into_any_element()
            }
            _ => div().into_any_element(),
        };

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .bg(t.bg)
            .child(top_bar)
            .child(surface)
            .child(bottom_bar)
    }

    /// Phase B: the staged-file preview surface. Images render straight
    /// from the file via the img element; video posters and audio
    /// waveforms come from the background loader and only display once
    /// `preview_loaded_for` matches the staged input.
    fn render_staged_preview(
        &self,
        tool_id: &str,
        input: &std::path::Path,
        t: ThemeTokens,
    ) -> gpui_kit::AnyElement {
        let loaded = self.preview_loaded_for.as_deref() == Some(input);
        let frame = |child: gpui_kit::AnyElement| {
            div()
                .id("workspace-preview")
                .flex_1()
                .w_full()
                .rounded_lg()
                .bg(t.surface)
                .border_1()
                .border_color(t.border)
                .overflow_hidden()
                .flex()
                .items_center()
                .justify_center()
                .child(child)
                .into_any_element()
        };
        match tool_id {
            "image-resizer" => frame(
                gpui_kit::img(input)
                    .object_fit(gpui_kit::ObjectFit::Contain)
                    .size_full()
                    .into_any_element(),
            ),
            "video-editor" => {
                if loaded {
                    if let Some(poster) = &self.preview_poster {
                        return frame(
                            gpui_kit::img(poster.as_path())
                                .object_fit(gpui_kit::ObjectFit::Contain)
                                .size_full()
                                .into_any_element(),
                        );
                    }
                }
                frame(self.preview_status_text(t))
            }
            "audio-cropper" => {
                if loaded && !self.waveform_peaks.is_empty() {
                    let mut bars = div()
                        .id("workspace-waveform")
                        .flex()
                        .items_center()
                        .gap_1()
                        .w_full()
                        .h_full()
                        .p_4();
                    for peak in &self.waveform_peaks {
                        bars = bars.child(
                            div()
                                .flex_1()
                                .h(gpui_kit::relative(peak.max(0.02)))
                                .rounded_sm()
                                .bg(t.primary),
                        );
                    }
                    return frame(bars.into_any_element());
                }
                frame(self.preview_status_text(t))
            }
            _ => frame(self.preview_status_text(t)),
        }
    }

    fn preview_status_text(&self, t: ThemeTokens) -> gpui_kit::AnyElement {
        let text = if self.preview_loading {
            "Loading preview…"
        } else {
            "Preview unavailable for this file"
        };
        div()
            .text_sm()
            .text_color(t.text_muted)
            .child(text)
            .into_any_element()
    }
}
