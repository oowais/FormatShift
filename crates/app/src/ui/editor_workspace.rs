//! Editor workspace (phase A of the editor redesign): when an editor tool
//! (video editor, audio cropper, image resizer) is selected, the center
//! pane becomes a dedicated workspace instead of the tool grid — top bar
//! with back navigation and file info, a large preview surface (media
//! previews land in phase B), and a bottom bar hosting the trim range
//! inputs. The right inspector keeps the file card and grouped options.

use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use crate::AppView;
use crate::{CropCorner, TrimEdge};
use formatshift_core::types::ToolKind;
use gpui_kit::component::input::Input;
use gpui_kit::{div, prelude::*, px, Context, FontWeight, IntoElement};

/// Phase B/C preview payloads from the background loader.
enum PreviewData {
    Poster {
        path: std::path::PathBuf,
        filmstrip: Option<std::path::PathBuf>,
        width: u32,
        height: u32,
        duration: f64,
    },
    Wave {
        peaks: Vec<f32>,
        duration: f64,
    },
}

/// Phase C: drag ghost rendered while a trim handle is dragged.
struct TrimGhost;

impl gpui_kit::Render for TrimGhost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .w(px(6.))
            .h(px(28.))
            .rounded_full()
            .bg(gpui_kit::rgb(0x8b5cf6))
            .into_any_element()
    }
}

/// Phase C2: drag ghost rendered while a crop corner handle is dragged.
struct CropGhost;

impl gpui_kit::Render for CropGhost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .size(px(14.))
            .rounded_full()
            .bg(gpui_kit::rgb(0x8b5cf6))
            .into_any_element()
    }
}

/// Phase C2b: drag payload for the before/after compare slider divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CompareDrag;

impl AppView {
    /// True for tools that get the dedicated workspace center pane.
    /// Includes the three interactive editors plus the two utilities
    /// (privacy cleaner, video to frames) — all benefit from the full-
    /// height workspace with file card and grouped options.
    pub(crate) fn is_editor_tool(tool: &formatshift_core::types::Tool) -> bool {
        matches!(
            tool.kind,
            ToolKind::Editor | ToolKind::Metadata | ToolKind::Frames
        )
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
        // Reset zoom and stop playback when a new file is staged.
        if self.preview_loaded_for.as_deref() != Some(&input) {
            self.media_zoom = 1.0;
            self.stop_video_player();
        }
        if tool_id == "image-resizer" {
            // Rendered directly from the file by the img element.
            self.preview_loaded_for = Some(input);
            // Phase C2b: also kick off the "after" preview for the
            // before/after compare slider.
            self.schedule_resize_preview(cx);
            return;
        }
        if tool_id == "privacy-cleaner" {
            // Image inputs render directly; other types show a metadata
            // summary in the workspace (no media preview needed).
            let is_image = input
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| {
                    matches!(
                        e.to_lowercase().as_str(),
                        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "tif" | "tiff" | "avif"
                    )
                })
                .unwrap_or(false);
            if is_image {
                self.preview_loaded_for = Some(input);
                return;
            }
            // Non-image: mark as loaded so the workspace shows the file
            // card without a media preview.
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
                        "video-editor" | "video-to-frames" => {
                            let info =
                                formatshift_core::ffmpeg::probe_streams(&rt.bin.ffprobe, &input)
                                    .ok()?;
                            let out = std::env::temp_dir().join(format!(
                                "formatshift-poster-{}-{generation}.png",
                                std::process::id()
                            ));
                            formatshift_core::ffmpeg::poster_frame(&rt.bin, &input, &out, 1.0)
                                .ok()?;
                            let strip = std::env::temp_dir().join(format!(
                                "formatshift-strip-{}-{generation}.png",
                                std::process::id()
                            ));
                            let filmstrip = formatshift_core::ffmpeg::filmstrip_png(
                                &rt.bin,
                                &input,
                                &strip,
                                info.duration,
                                10,
                            )
                            .ok()
                            .map(|_| strip);
                            Some(PreviewData::Poster {
                                path: out,
                                filmstrip,
                                width: info.width,
                                height: info.height,
                                duration: info.duration,
                            })
                        }
                        "audio-cropper" => {
                            let info =
                                formatshift_core::ffmpeg::probe_streams(&rt.bin.ffprobe, &input)
                                    .ok()?;
                            let peaks =
                                formatshift_core::ffmpeg::audio_peaks(&rt.bin, &input, 240).ok()?;
                            Some(PreviewData::Wave {
                                peaks,
                                duration: info.duration,
                            })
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
                    Some(PreviewData::Poster {
                        path,
                        filmstrip,
                        width,
                        height,
                        duration,
                    }) => {
                        if let Some(old) = view.preview_poster.take() {
                            let _ = std::fs::remove_file(old);
                        }
                        if let Some(old) = view.preview_filmstrip.take() {
                            let _ = std::fs::remove_file(old);
                        }
                        view.preview_poster = Some(path);
                        view.preview_filmstrip = filmstrip;
                        view.preview_width = width;
                        view.preview_height = height;
                        view.preview_duration = duration;
                    }
                    Some(PreviewData::Wave { peaks, duration }) => {
                        view.waveform_peaks = peaks;
                        view.preview_duration = duration;
                    }
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Phase C2b: schedule a debounced regeneration of the image-resizer
    /// "after" preview. No-op for other tools or when no file is staged.
    /// The 400ms debounce coalesces rapid option changes (slider drags,
    /// pill clicks) into a single background render. A generation counter
    /// ensures only the latest result is displayed.
    pub(crate) fn schedule_resize_preview(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        if tool.id != "image-resizer" {
            return;
        }
        let Some(input) = self.model.input_files().first().cloned() else {
            return;
        };
        let options = self.model.options_for(tool);

        self.resize_preview_generation += 1;
        let generation = self.resize_preview_generation;
        self.resize_preview_for = Some(input.clone());
        self.resize_preview_loading = true;

        cx.spawn(async move |this, cx| {
            // Debounce: wait for the user to stop changing options.
            cx.background_executor()
                .timer(std::time::Duration::from_millis(400))
                .await;
            let out = std::env::temp_dir().join(format!(
                "formatshift-resize-preview-{}-{generation}.png",
                std::process::id()
            ));
            let result = cx
                .background_executor()
                .spawn(async move {
                    formatshift_core::tools::editors::resize_preview_png(
                        &input, &out, &options, 512,
                    )
                    .ok()
                    .map(|_| out)
                })
                .await;
            let _ = this.update(cx, |view, cx| {
                // A newer schedule superseded this one — drop the result.
                if view.resize_preview_generation != generation {
                    return;
                }
                view.resize_preview_loading = false;
                if let Some(path) = result {
                    if let Some(old) = view.resize_preview.take() {
                        let _ = std::fs::remove_file(old);
                    }
                    view.resize_preview = Some(path);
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
                        .child(self.info_text(tool, file_size.as_deref())),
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
            self.render_staged_preview(tool_id, &input, t, cx)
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
            Some("video-editor") => {
                let mut col = div().flex().flex_col().w_full().min_w(px(0.));
                // Phase C: filmstrip timeline with draggable trim handles.
                if let Some(strip) = self.preview_filmstrip.clone() {
                    let (from, to) = self.trim_fractions("video-editor");
                    col = col.child(
                        div()
                            .id("workspace-timeline")
                            .relative()
                            .w_full()
                            .h(px(72.))
                            .border_t_1()
                            .border_color(t.border)
                            .child(
                                gpui_kit::img(strip.as_path())
                                    .object_fit(gpui_kit::ObjectFit::Fill)
                                    .size_full(),
                            )
                            .child(self.trim_overlay("video-editor", from, to, t, cx)),
                    );
                }
                col.child(self.trim_inputs_bar("video-editor", t))
                    .into_any_element()
            }
            Some("audio-cropper") => self.trim_inputs_bar("audio-cropper", t),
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
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let loaded = self.preview_loaded_for.as_deref() == Some(input);

        match tool_id {
            "image-resizer" => {
                // Phase C2b: before/after compare slider when the "after"
                // preview is ready; plain image otherwise.
                let preview_ready = self.resize_preview_for.as_deref() == Some(input)
                    && self.resize_preview.is_some();
                if preview_ready {
                    if let Some(after) = self.resize_preview.clone() {
                        return self.media_frame(self.compare_slider(input, &after, t, cx), t, cx);
                    }
                }
                let mut content = div().relative().size_full().child(
                    gpui_kit::img(input)
                        .object_fit(gpui_kit::ObjectFit::Contain)
                        .size_full(),
                );
                if self.resize_preview_loading {
                    content = content.child(
                        div()
                            .absolute()
                            .bottom(px(8.))
                            .right(px(8.))
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(t.scrim)
                            .text_xs()
                            .text_color(t.text_muted)
                            .child("Updating preview…"),
                    );
                }
                self.media_frame(content.into_any_element(), t, cx)
            }
            "video-editor" => {
                if loaded {
                    if let Some(poster) = &self.preview_poster {
                        // Phase C2: wrap the poster in an aspect-ratio
                        // container so the crop overlay aligns exactly with
                        // the displayed image. ObjectFit::Fill is safe here
                        // because the container matches the video's ratio.
                        let aspect = if self.preview_width > 0 && self.preview_height > 0 {
                            self.preview_width as f32 / self.preview_height as f32
                        } else {
                            16.0 / 9.0
                        };
                        let (rx, ry, rw, rh) = self.crop_fractions("video-editor");
                        // When playing, render the latest decoded frame
                        // from the ffmpeg pipe; otherwise show the poster.
                        let media: gpui_kit::AnyElement = if self.player_playing {
                            if let Some(frame) = &self.current_frame {
                                gpui_kit::img(frame.clone())
                                    .object_fit(gpui_kit::ObjectFit::Fill)
                                    .size_full()
                                    .into_any_element()
                            } else {
                                gpui_kit::img(poster.as_path())
                                    .object_fit(gpui_kit::ObjectFit::Fill)
                                    .size_full()
                                    .into_any_element()
                            }
                        } else {
                            gpui_kit::img(poster.as_path())
                                .object_fit(gpui_kit::ObjectFit::Fill)
                                .size_full()
                                .into_any_element()
                        };
                        return self.media_frame(
                            div()
                                .relative()
                                .aspect_ratio(aspect)
                                .max_w_full()
                                .max_h_full()
                                .w_full()
                                .child(media)
                                .child(self.crop_overlay("video-editor", (rx, ry, rw, rh), t, cx))
                                .child(self.play_button(t, cx))
                                .into_any_element(),
                            t,
                            cx,
                        );
                    }
                }
                self.media_frame(self.preview_status_text(t), t, cx)
            }
            "audio-cropper" => {
                if loaded && !self.waveform_peaks.is_empty() {
                    let (from, to) = self.trim_fractions("audio-cropper");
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
                    // Phase C: trim handles overlay the waveform.
                    let timeline = div()
                        .id("workspace-timeline")
                        .relative()
                        .w_full()
                        .h_full()
                        .child(bars)
                        .child(self.trim_overlay("audio-cropper", from, to, t, cx));
                    return self.media_frame(timeline.into_any_element(), t, cx);
                }
                self.media_frame(self.preview_status_text(t), t, cx)
            }
            "video-to-frames" => {
                // Poster preview, same source as the video editor but
                // without crop/play overlays — this tool extracts frames.
                if loaded {
                    if let Some(poster) = &self.preview_poster {
                        let aspect = if self.preview_width > 0 && self.preview_height > 0 {
                            self.preview_width as f32 / self.preview_height as f32
                        } else {
                            16.0 / 9.0
                        };
                        return self.media_frame(
                            div()
                                .relative()
                                .aspect_ratio(aspect)
                                .max_w_full()
                                .max_h_full()
                                .w_full()
                                .child(
                                    gpui_kit::img(poster.as_path())
                                        .object_fit(gpui_kit::ObjectFit::Fill)
                                        .size_full(),
                                )
                                .into_any_element(),
                            t,
                            cx,
                        );
                    }
                }
                self.media_frame(self.preview_status_text(t), t, cx)
            }
            "privacy-cleaner" => {
                // Image inputs render directly; other types get a simple
                // info message (metadata is shown in the inspector).
                let is_image = input
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| {
                        matches!(
                            e.to_lowercase().as_str(),
                            "jpg"
                                | "jpeg"
                                | "png"
                                | "gif"
                                | "webp"
                                | "bmp"
                                | "tif"
                                | "tiff"
                                | "avif"
                        )
                    })
                    .unwrap_or(false);
                if is_image {
                    return self.media_frame(
                        gpui_kit::img(input)
                            .object_fit(gpui_kit::ObjectFit::Contain)
                            .size_full()
                            .into_any_element(),
                        t,
                        cx,
                    );
                }
                self.media_frame(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .text_color(t.text_muted)
                                .child("Metadata inspection — no media preview"),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(t.text_muted)
                                .child("Run the cleaner to see what metadata will be stripped."),
                        )
                        .into_any_element(),
                    t,
                    cx,
                )
            }
            _ => self.media_frame(self.preview_status_text(t), t, cx),
        }
    }

    /// Floating zoom controls for the media viewer — bottom-right overlay
    /// with zoom-out, percentage (click to reset to fit), and zoom-in.
    fn zoom_controls(&self, t: ThemeTokens, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let zoom = self.media_zoom;
        let btn = |id: &'static str, label: &'static str, delta: f32| {
            div()
                .id(id)
                .px_2()
                .py_1()
                .rounded_md()
                .text_sm()
                .text_color(t.text_muted)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let z = (this.media_zoom * delta).clamp(0.25, 8.0);
                    this.media_zoom = if (z - 1.0).abs() < 0.01 { 1.0 } else { z };
                    cx.notify();
                }))
        };
        div()
            .absolute()
            .bottom(px(8.))
            .right(px(8.))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1()
            .rounded_lg()
            .bg(t.scrim)
            .border_1()
            .border_color(t.border)
            .child(btn("zoom-out", "−", 1.0 / 1.25))
            .child(
                div()
                    .id("zoom-reset")
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .text_color(t.text_muted)
                    .cursor_pointer()
                    .hover(|s| s.text_color(t.text))
                    .child(if (zoom - 1.0).abs() < 0.01 {
                        "Fit".to_string()
                    } else {
                        format!("{:.0}%", zoom * 100.0)
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.media_zoom = 1.0;
                        cx.notify();
                    })),
            )
            .child(btn("zoom-in", "+", 1.25))
            .into_any_element()
    }

    /// Real-time play/pause button overlaid at the center of the video
    /// poster. Toggles the ffmpeg rawvideo pipe player; while playing,
    /// a timer polls the frame channel at the video's native FPS.
    fn play_button(&self, t: ThemeTokens, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        let playing = self.player_playing;
        div()
            .id("video-play-button")
            .absolute()
            .left(gpui_kit::relative(0.5))
            .top(gpui_kit::relative(0.5))
            .size(px(56.))
            .ml(px(-28.))
            .mt(px(-28.))
            .rounded_full()
            .bg(t.scrim)
            .border_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.primary.opacity(0.8)))
            .child(
                div()
                    .text_xl()
                    .text_color(t.text)
                    .child(if playing { "❚❚" } else { "▶" }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                if this.player_playing {
                    this.stop_video_player();
                } else {
                    this.start_video_player(cx);
                }
                cx.notify();
            }))
            .into_any_element()
    }

    /// Spawn the real-time video player: ffmpeg decodes to raw BGRA
    /// frames on a pipe, a background thread wraps them in RenderImage,
    /// and a timer polls the channel at the native frame rate.
    fn start_video_player(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        if tool.id != "video-editor" {
            return;
        }
        let Some(input) = self.model.input_files().first().cloned() else {
            return;
        };
        let Ok(rt) = formatshift_core::runtime::resolve_any() else {
            return;
        };
        let Ok(player) =
            crate::video_player::VideoPlayer::spawn(&rt.bin.ffmpeg, &rt.bin.ffprobe, &input)
        else {
            return;
        };
        let fps = player.fps;
        self.video_player = Some(player);
        self.player_playing = true;
        self.current_frame = None;

        // Poll the frame channel at the video's native frame rate.
        let interval = std::time::Duration::from_secs_f64(1.0 / fps.max(1.0));
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(interval).await;
            let keep_going = this
                .update(cx, |view, cx| {
                    if !view.player_playing {
                        return false;
                    }
                    let finished = view
                        .video_player
                        .as_ref()
                        .map(|p| p.is_finished())
                        .unwrap_or(true);
                    let frame = view.video_player.as_ref().and_then(|p| p.try_recv_latest());
                    if let Some(frame) = frame {
                        view.current_frame = Some(frame);
                        cx.notify();
                    }
                    if finished {
                        // End of video — stop playback, keep last frame.
                        view.player_playing = false;
                        view.video_player = None;
                        cx.notify();
                        return false;
                    }
                    true
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
        })
        .detach();
    }

    /// Stop playback: drop the player (kills ffmpeg, joins reader
    /// thread) and clear the current frame.
    fn stop_video_player(&mut self) {
        self.player_playing = false;
        self.video_player = None;
        self.current_frame = None;
    }

    /// Export progress overlay shown on the media area while a job for
    /// the current tool is running. Semi-transparent so the media stays
    /// visible behind it.
    fn export_progress_overlay(
        &self,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let tool = self.model.selected_tool();
        let Some(tool) = tool else {
            return div().into_any_element();
        };
        let running = self.model.jobs().into_iter().find(|j| {
            j.tool_id == tool.id && j.status == formatshift_core::types::JobStatus::Running
        });
        let Some(job) = running else {
            return div().into_any_element();
        };
        let pct = (job.progress * 100.0).round() as u32;
        let job_id = job.id;
        div()
            .absolute()
            .size_full()
            .bg(t.scrim.opacity(0.85))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.text)
                    .child("Exporting…"),
            )
            .child(
                div()
                    .w(px(240.))
                    .h(px(6.))
                    .rounded_full()
                    .bg(t.surface_hover)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(gpui_kit::relative(job.progress.clamp(0.0, 1.0)))
                            .rounded_full()
                            .bg(t.primary),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(format!("{pct}%")),
            )
            .child(
                div()
                    .id("export-cancel")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .text_xs()
                    .text_color(t.text_muted)
                    .border_1()
                    .border_color(t.border)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_hover).text_color(t.text))
                    .child("Cancel")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.engine.cancel(job_id);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }

    /// Media frame: wraps editor preview content in a scroll + zoom
    /// container. At zoom = 1.0 the content fits the viewport; above 1.0
    /// scrollbars appear; below 1.0 it shrinks. Zoom controls float in
    /// the bottom-right corner.
    fn media_frame(
        &self,
        child: gpui_kit::AnyElement,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let zoom = self.media_zoom;
        div()
            .id("workspace-preview")
            .flex_1()
            .w_full()
            .rounded_lg()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .relative()
            .child(
                div()
                    .id("workspace-media-scroll")
                    .size_full()
                    .overflow_scroll()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .flex_none()
                            .w(gpui_kit::relative(zoom))
                            .h(gpui_kit::relative(zoom))
                            .child(child),
                    ),
            )
            .child(self.zoom_controls(t, cx))
            .child(self.export_progress_overlay(t, cx))
            .into_any_element()
    }

    /// Phase C2b: before/after compare slider for the image resizer.
    /// The "after" preview is the base layer; the original is clipped to
    /// the left of the draggable divider. Both images are contained
    /// within the same box so they align pixel-perfectly.
    fn compare_slider(
        &self,
        before: &std::path::Path,
        after: &std::path::Path,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let divider = self.compare_divider.clamp(0.02, 0.98);
        // The before image sits inside a clip wrapper of `divider` width;
        // its own width is scaled by 1/divider so it matches the outer
        // container exactly (same ObjectFit::Contain box as the after
        // image). Avoid division by zero with the clamp above.
        let inv = 1.0 / divider;
        let label = |text: &str, left: bool| {
            div()
                .absolute()
                .top(px(8.))
                .when(left, |d| d.left(px(8.)))
                .when(!left, |d| d.right(px(8.)))
                .px_2()
                .py_1()
                .rounded_md()
                .bg(t.scrim)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text)
                .child(text.to_string())
        };
        div()
            .id("workspace-compare")
            .relative()
            .size_full()
            .can_drop(|payload, _, _| payload.is::<CompareDrag>())
            .on_drag_move::<CompareDrag>(cx.listener(
                |this, event: &gpui_kit::DragMoveEvent<CompareDrag>, _, cx| {
                    let w = f32::from(event.bounds.size.width);
                    if w <= 0.0 {
                        return;
                    }
                    let x = f32::from(event.event.position.x - event.bounds.origin.x);
                    this.compare_divider = (x / w).clamp(0.02, 0.98);
                    cx.notify();
                },
            ))
            // Base layer: the "after" preview.
            .child(
                gpui_kit::img(after)
                    .object_fit(gpui_kit::ObjectFit::Contain)
                    .size_full(),
            )
            // Top layer: the original, clipped to the left of the divider.
            // The before img sits inside a size-matcher div (same dims as
            // the outer container) so it is in normal flow — an absolutely
            // positioned Img conflicts with its auto aspect_ratio and
            // renders at intrinsic size instead of being contained.
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(gpui_kit::relative(divider))
                    .overflow_hidden()
                    .child(
                        div()
                            .absolute()
                            .left(px(0.))
                            .top(px(0.))
                            .bottom(px(0.))
                            .w(gpui_kit::relative(inv))
                            .child(
                                gpui_kit::img(before)
                                    .object_fit(gpui_kit::ObjectFit::Contain)
                                    .size_full(),
                            ),
                    ),
            )
            // Divider line.
            .child(
                div()
                    .absolute()
                    .left(gpui_kit::relative(divider))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(px(2.))
                    .ml(px(-1.))
                    .bg(t.primary),
            )
            // Draggable divider handle.
            .child(
                div()
                    .id("compare-handle")
                    .absolute()
                    .left(gpui_kit::relative(divider))
                    .top(gpui_kit::relative(0.5))
                    .size(px(28.))
                    .ml(px(-14.))
                    .mt(px(-14.))
                    .rounded_full()
                    .bg(t.primary)
                    .border_2()
                    .border_color(t.on_primary)
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().text_xs().text_color(t.on_primary).child("<>"))
                    .on_drag(CompareDrag, |_c, _offset, _window, cx| {
                        cx.new(|_| CropGhost)
                    }),
            )
            .child(label("Before", true))
            .child(label("After", false))
            .into_any_element()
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

    /// Phase C: top-bar readout — probed dimensions and duration first,
    /// then file size and the format summary.
    fn info_text(
        &self,
        tool: Option<&formatshift_core::types::Tool>,
        size: Option<&str>,
    ) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.preview_width > 0 && self.preview_height > 0 {
            parts.push(format!("{}×{}", self.preview_width, self.preview_height));
        }
        if self.preview_duration > 0.0 {
            let total = self.preview_duration.round() as u64;
            parts.push(format!("{}:{:02}", total / 60, total % 60));
        }
        if let Some(size) = size {
            parts.push(size.to_string());
        }
        if let Some(tool) = tool {
            parts.push(format!(
                "{} → .{}",
                tool.input_formats.join(", ").to_uppercase(),
                tool.output_format
            ));
        }
        parts.join(" · ")
    }

    /// Phase C: current trim fractions (0..1) read from the range option.
    fn trim_fractions(&self, tool_id: &str) -> (f32, f32) {
        let duration = self.preview_duration;
        if duration <= 0.0 {
            return (0.0, 1.0);
        }
        let range_id = if tool_id == "video-editor" {
            "trim"
        } else {
            "segment"
        };
        let Some(tool) = self.model.selected_tool() else {
            return (0.0, 1.0);
        };
        let options = self.model.options_for(tool);
        let (from_s, to_s) = match options.get(range_id) {
            Some(formatshift_core::types::OptionValue::Range { from, to }) => {
                (from.as_str(), to.as_str())
            }
            _ => ("", ""),
        };
        let from = from_s.trim().parse::<f64>().unwrap_or(0.0);
        let to = to_s.trim().parse::<f64>().unwrap_or(duration);
        (
            (from / duration).clamp(0.0, 1.0) as f32,
            (to / duration).clamp(0.0, 1.0) as f32,
        )
    }

    /// Phase C: write a trim-handle drag position into the range option
    /// (plain seconds, which the FFmpeg builders pass through).
    fn apply_trim_drag(
        &mut self,
        tool_id: &str,
        edge: TrimEdge,
        fraction: f32,
        cx: &mut Context<Self>,
    ) {
        let duration = self.preview_duration;
        if duration <= 0.0 {
            return;
        }
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        if tool.id != tool_id {
            return;
        }
        let range_id = if tool_id == "video-editor" {
            "trim"
        } else {
            "segment"
        };
        let options = self.model.options_for(tool);
        let (from_s, to_s) = match options.get(range_id) {
            Some(formatshift_core::types::OptionValue::Range { from, to }) => {
                (from.clone(), to.clone())
            }
            _ => (String::new(), String::new()),
        };
        let from_secs = from_s.trim().parse::<f64>().unwrap_or(0.0);
        let to_secs = to_s.trim().parse::<f64>().unwrap_or(duration);
        let secs = fraction as f64 * duration;
        let (new_from, new_to) = match edge {
            TrimEdge::From => (secs.clamp(0.0, (to_secs - 0.1).max(0.0)), to_secs),
            TrimEdge::To => (from_secs, secs.clamp(from_secs + 0.1, duration)),
        };
        self.model.set_option(
            tool_id,
            range_id,
            formatshift_core::types::OptionValue::Range {
                from: format!("{new_from:.3}"),
                to: format!("{new_to:.3}"),
            },
        );
        cx.notify();
    }

    /// Phase C: trim overlay for a timeline — dimmed out-of-range regions
    /// plus draggable From/To handles. Drag moves write the range option
    /// continuously, so the preview and the inputs stay in sync.
    fn trim_overlay(
        &self,
        tool_id: &str,
        from: f32,
        to: f32,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let handle = |edge: TrimEdge, fraction: f32, side: &str| {
            div()
                .id(format!("trim-handle-{side}"))
                .absolute()
                .top(px(0.))
                .bottom(px(0.))
                .w(px(14.))
                .bg(t.primary)
                .rounded_full()
                .border_1()
                .border_color(t.on_primary)
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_1()
                .when(side == "from", |d| d.left(gpui_kit::relative(fraction)))
                .when(side == "to", |d| {
                    d.right(gpui_kit::relative(1.0 - fraction))
                })
                // Grip lines for visual affordance.
                .child(
                    div()
                        .w(px(2.))
                        .h(px(12.))
                        .rounded_full()
                        .bg(t.on_primary.opacity(0.7)),
                )
                .child(
                    div()
                        .w(px(2.))
                        .h(px(12.))
                        .rounded_full()
                        .bg(t.on_primary.opacity(0.7)),
                )
                .child(
                    div()
                        .w(px(2.))
                        .h(px(12.))
                        .rounded_full()
                        .bg(t.on_primary.opacity(0.7)),
                )
                .on_drag(edge, |_edge, _offset, _window, cx| cx.new(|_| TrimGhost))
                .into_any_element()
        };
        let drag_tool = tool_id.to_string();
        div()
            .id("workspace-trim-overlay")
            .absolute()
            .size_full()
            .can_drop(|payload, _, _| payload.is::<TrimEdge>())
            .on_drag_move::<TrimEdge>(cx.listener(
                move |this, event: &gpui_kit::DragMoveEvent<TrimEdge>, _, cx| {
                    let edge = *event.drag(cx);
                    let width = f32::from(event.bounds.size.width);
                    if width <= 0.0 {
                        return;
                    }
                    let x = f32::from(event.event.position.x - event.bounds.origin.x);
                    let fraction = (x / width).clamp(0.0, 1.0);
                    this.apply_trim_drag(&drag_tool, edge, fraction, cx);
                },
            ))
            .child(
                div()
                    .absolute()
                    .left(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(gpui_kit::relative(from))
                    .bg(t.scrim),
            )
            .child(
                div()
                    .absolute()
                    .right(px(0.))
                    .top(px(0.))
                    .bottom(px(0.))
                    .w(gpui_kit::relative(1.0 - to))
                    .bg(t.scrim),
            )
            .child(handle(TrimEdge::From, from, "from"))
            .child(handle(TrimEdge::To, to, "to"))
            .into_any_element()
    }

    /// Phase C2: read the crop rectangle option as (x, y, w, h) fractions.
    /// Returns the full frame (0, 0, 1, 1) when unset.
    fn crop_fractions(&self, tool_id: &str) -> (f32, f32, f32, f32) {
        let Some(tool) = self.model.selected_tool() else {
            return (0.0, 0.0, 1.0, 1.0);
        };
        if tool.id != tool_id {
            return (0.0, 0.0, 1.0, 1.0);
        }
        let options = self.model.options_for(tool);
        match options.get("crop_rect") {
            Some(formatshift_core::types::OptionValue::Rect { x, y, w, h }) => {
                (*x as f32, *y as f32, *w as f32, *h as f32)
            }
            _ => (0.0, 0.0, 1.0, 1.0),
        }
    }

    /// Phase C2: write a crop-corner drag into the crop_rect option.
    /// `fx`/`fy` are the pointer position as fractions of the displayed
    /// image (0.0-1.0). The dragged corner moves to the pointer; the
    /// opposite corner stays anchored. Minimum crop size is 5%.
    fn apply_crop_drag(
        &mut self,
        tool_id: &str,
        corner: CropCorner,
        fx: f32,
        fy: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        if tool.id != tool_id {
            return;
        }
        let (x, y, w, h) = self.crop_fractions(tool_id);
        let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
        let (fx, fy) = (fx as f64, fy as f64);
        const MIN: f64 = 0.05;

        let (nx, ny, nw, nh) = match corner {
            CropCorner::TopLeft => {
                let nx = fx.clamp(0.0, x + w - MIN);
                let ny = fy.clamp(0.0, y + h - MIN);
                (nx, ny, (x + w) - nx, (y + h) - ny)
            }
            CropCorner::TopRight => {
                let ny = fy.clamp(0.0, y + h - MIN);
                let nw = (fx - x).clamp(MIN, 1.0 - x);
                (x, ny, nw, (y + h) - ny)
            }
            CropCorner::BottomLeft => {
                let nx = fx.clamp(0.0, x + w - MIN);
                let nh = (fy - y).clamp(MIN, 1.0 - y);
                (nx, y, (x + w) - nx, nh)
            }
            CropCorner::BottomRight => {
                let nw = (fx - x).clamp(MIN, 1.0 - x);
                let nh = (fy - y).clamp(MIN, 1.0 - y);
                (x, y, nw, nh)
            }
        };
        self.model.set_option(
            tool_id,
            "crop_rect",
            formatshift_core::types::OptionValue::Rect {
                x: nx,
                y: ny,
                w: nw,
                h: nh,
            },
        );
        cx.notify();
    }

    /// Phase C2: crop overlay on the poster frame — dimmed out-of-crop
    /// regions, a border around the crop area, rule-of-thirds grid, and
    /// four draggable corner handles. Drag writes the crop_rect option
    /// continuously. `rect` is (x, y, w, h) as fractions of the frame.
    fn crop_overlay(
        &self,
        tool_id: &str,
        rect: (f32, f32, f32, f32),
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let (rx, ry, rw, rh) = rect;
        let crop_active = (rx, ry, rw, rh) != (0.0, 0.0, 1.0, 1.0);
        let handle = |corner: CropCorner, left: f32, top: f32, name: &str| {
            div()
                .id(format!("crop-handle-{name}"))
                .absolute()
                .left(gpui_kit::relative(left))
                .top(gpui_kit::relative(top))
                .size(px(14.))
                .ml(px(-7.))
                .mt(px(-7.))
                .rounded_full()
                .bg(t.primary)
                .border_2()
                .border_color(t.on_primary)
                .cursor_pointer()
                .on_drag(corner, |_c, _offset, _window, cx| cx.new(|_| CropGhost))
                .into_any_element()
        };
        let drag_tool = tool_id.to_string();
        let mut overlay = div()
            .id("workspace-crop-overlay")
            .absolute()
            .size_full()
            .can_drop(|payload, _, _| payload.is::<CropCorner>())
            .on_drag_move::<CropCorner>(cx.listener(
                move |this, event: &gpui_kit::DragMoveEvent<CropCorner>, _, cx| {
                    let corner = *event.drag(cx);
                    let w = f32::from(event.bounds.size.width);
                    let h = f32::from(event.bounds.size.height);
                    if w <= 0.0 || h <= 0.0 {
                        return;
                    }
                    let fx = (f32::from(event.event.position.x - event.bounds.origin.x) / w)
                        .clamp(0.0, 1.0);
                    let fy = (f32::from(event.event.position.y - event.bounds.origin.y) / h)
                        .clamp(0.0, 1.0);
                    this.apply_crop_drag(&drag_tool, corner, fx, fy, cx);
                },
            ));

        if crop_active {
            // Dimmed regions outside the crop rect (top, bottom, left, right).
            overlay = overlay
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .top(px(0.))
                        .h(gpui_kit::relative(ry))
                        .bg(t.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .right(px(0.))
                        .bottom(px(0.))
                        .h(gpui_kit::relative(1.0 - ry - rh))
                        .bg(t.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(gpui_kit::relative(ry))
                        .h(gpui_kit::relative(rh))
                        .w(gpui_kit::relative(rx))
                        .bg(t.scrim),
                )
                .child(
                    div()
                        .absolute()
                        .right(px(0.))
                        .top(gpui_kit::relative(ry))
                        .h(gpui_kit::relative(rh))
                        .w(gpui_kit::relative(1.0 - rx - rw))
                        .bg(t.scrim),
                )
                // Crop area border.
                .child(
                    div()
                        .absolute()
                        .left(gpui_kit::relative(rx))
                        .top(gpui_kit::relative(ry))
                        .w(gpui_kit::relative(rw))
                        .h(gpui_kit::relative(rh))
                        .border_2()
                        .border_color(t.primary),
                )
                // Rule-of-thirds grid lines.
                .child(
                    div()
                        .absolute()
                        .left(gpui_kit::relative(rx + rw / 3.0))
                        .top(gpui_kit::relative(ry))
                        .w(px(1.))
                        .h(gpui_kit::relative(rh))
                        .bg(t.primary.opacity(0.4)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui_kit::relative(rx + 2.0 * rw / 3.0))
                        .top(gpui_kit::relative(ry))
                        .w(px(1.))
                        .h(gpui_kit::relative(rh))
                        .bg(t.primary.opacity(0.4)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui_kit::relative(rx))
                        .top(gpui_kit::relative(ry + rh / 3.0))
                        .h(px(1.))
                        .w(gpui_kit::relative(rw))
                        .bg(t.primary.opacity(0.4)),
                )
                .child(
                    div()
                        .absolute()
                        .left(gpui_kit::relative(rx))
                        .top(gpui_kit::relative(ry + 2.0 * rh / 3.0))
                        .h(px(1.))
                        .w(gpui_kit::relative(rw))
                        .bg(t.primary.opacity(0.4)),
                );
        }

        // Corner handles always visible so the user can start a crop.
        overlay
            .child(handle(CropCorner::TopLeft, rx, ry, "tl"))
            .child(handle(CropCorner::TopRight, rx + rw, ry, "tr"))
            .child(handle(CropCorner::BottomLeft, rx, ry + rh, "bl"))
            .child(handle(CropCorner::BottomRight, rx + rw, ry + rh, "br"))
            .into_any_element()
    }

    /// Phase C: the From/To inputs row under the timeline (video) or
    /// waveform (audio), wired to the same range option entities.
    fn trim_inputs_bar(&self, tool_id: &str, t: ThemeTokens) -> gpui_kit::AnyElement {
        let range_id = if tool_id == "video-editor" {
            "trim"
        } else {
            "segment"
        };
        let from_key = format!("{tool_id}/{range_id}/from");
        let to_key = format!("{tool_id}/{range_id}/to");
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
}
