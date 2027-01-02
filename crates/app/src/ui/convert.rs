//! Conversion-flow wiring (the app actually converting files): native
//! file/folder pickers, job submission with runtime-consent gating, and
//! the engine-event poller that folds job progress into the model. The
//! panel itself lives in detail_panel.rs; all state lives in the model.

use crate::AppView;
use formatshift_appmodel::{required_runtimes, RuntimeKind, RuntimeStatus};
use formatshift_core::runtime::{required_caps_for_job, resolve_with_caps};
use formatshift_core::types::OptionsExt;
use formatshift_core::Error;
use gpui_kit::Context;
use std::time::Duration;

impl AppView {
    /// Native open-file dialog for the selected tool's inputs. Single
    /// selection unless the tool combines several inputs (image → PDF).
    pub(crate) fn pick_input_files(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        let multiple = tool.accepts_multi_input();
        let prompt = format!(
            "Choose {} file{}",
            tool.input_formats.join(" / "),
            if multiple { "s" } else { "" }
        );
        let accepted = tool.input_formats.to_vec();
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple,
            prompt: Some(prompt.into()),
        });
        cx.spawn(async move |this, cx| match rx.await {
            Ok(Ok(Some(paths))) => {
                // Single-input tools keep only the first path even if the
                // platform dialog returned several.
                let paths: Vec<_> = if multiple {
                    paths
                } else {
                    paths.into_iter().take(1).collect()
                };
                // The native dialog has no format filter — validate
                // extensions here so a wrong-type file never gets staged.
                let (valid, rejected): (Vec<_>, Vec<_>) = paths
                    .into_iter()
                    .partition(|p| path_has_accepted_ext(p, &accepted));
                let _ = this.update(cx, |view, cx| {
                    if valid.is_empty() {
                        let names = rejected
                            .iter()
                            .filter_map(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .collect::<Vec<_>>()
                            .join(", ");
                        view.picker_error(
                            format!(
                                "Unsupported file type: {names}. Expected: {}.",
                                accepted.join(", ")
                            ),
                            cx,
                        );
                        return;
                    }
                    if !rejected.is_empty() {
                        view.model.set_submit_error(Some(format!(
                            "Skipped {} unsupported file(s).",
                            rejected.len()
                        )));
                    }
                    view.model.set_input_files(valid);
                    // Phase B: kick off editor media previews off-thread.
                    view.load_editor_preview(cx);
                    cx.notify();
                });
            }
            Ok(Ok(None)) => {} // user cancelled the dialog
            Ok(Err(e)) => {
                let _ = this.update(cx, |view, cx| {
                    view.picker_error(format!("File dialog failed: {e}"), cx)
                });
            }
            Err(_) => {
                let _ = this.update(cx, |view, cx| {
                    view.picker_error("File dialog closed unexpectedly".to_string(), cx)
                });
            }
        })
        .detach();
    }

    /// Native folder picker for the output destination.
    pub(crate) fn pick_output_dir(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Choose output folder".into()),
        });
        cx.spawn(async move |this, cx| match rx.await {
            Ok(Ok(Some(paths))) => {
                if let Some(dir) = paths.into_iter().next() {
                    let _ = this.update(cx, |view, cx| {
                        view.model.set_output_dir(Some(dir));
                        cx.notify();
                    });
                }
            }
            Ok(Ok(None)) => {} // user cancelled the dialog
            Ok(Err(e)) => {
                let _ = this.update(cx, |view, cx| {
                    view.picker_error(format!("Folder dialog failed: {e}"), cx)
                });
            }
            Err(_) => {
                let _ = this.update(cx, |view, cx| {
                    view.picker_error("Folder dialog closed unexpectedly".to_string(), cx)
                });
            }
        })
        .detach();
    }

    /// Stage files from an OS drag-and-drop. GPUI routes external file
    /// drops through its internal drag-and-drop system with an
    /// `ExternalPaths` payload; the panel's drop zone receives them via
    /// `on_drop`. Folders are rejected; single-input tools keep the first
    /// file only. Extensions are validated against the tool's accepted
    /// formats — same gate as the file picker.
    pub(crate) fn stage_dropped_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let tool = self.model.selected_tool();
        let multiple = tool.map(|t| t.accepts_multi_input()).unwrap_or(false);
        let accepted: Vec<&str> = tool.map(|t| t.input_formats.to_vec()).unwrap_or_default();
        let files: Vec<_> = paths.into_iter().filter(|p| p.is_file()).collect();
        let (valid, rejected): (Vec<_>, Vec<_>) = files
            .into_iter()
            .partition(|p| path_has_accepted_ext(p, &accepted));
        let mut valid = valid;
        if !multiple {
            valid.truncate(1);
        }
        if valid.is_empty() {
            if rejected.is_empty() {
                self.model.set_submit_error(Some(
                    "No files in the drop — drop files, not folders".to_string(),
                ));
            } else {
                let names = rejected
                    .iter()
                    .filter_map(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(", ");
                self.model.set_submit_error(Some(format!(
                    "Unsupported file type: {names}. Expected: {}.",
                    accepted.join(", ")
                )));
            }
        } else {
            if !rejected.is_empty() {
                self.model.set_submit_error(Some(format!(
                    "Skipped {} unsupported file(s).",
                    rejected.len()
                )));
            }
            self.model.set_input_files(valid);
            // Phase B: kick off editor media previews off-thread.
            self.load_editor_preview(cx);
        }
        cx.notify();
    }

    /// Surface a picker failure in the panel instead of failing silently.
    fn picker_error(&mut self, message: String, cx: &mut Context<Self>) {
        self.model.set_submit_error(Some(message));
        cx.notify();
    }

    /// Gate on runtime availability, then submit the staged files. When a
    /// required runtime is missing, the consent dialog opens instead and
    /// the user re-clicks Convert once it is installed. FFmpeg is gated
    /// per job on the capabilities the staged input actually needs
    /// (issue #23); the upscaler stays a plain status check.
    ///
    /// The capability resolve runs `ffmpeg -version` (~50-100ms), so it
    /// is dispatched to a background task — the UI never blocks on it.
    pub(crate) fn submit_jobs(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        let options = self.model.options_for(tool);
        // Upscaler consent stays option-driven; FFmpeg gating moved to
        // per-job capability resolution below (issue #23).
        for kind in required_runtimes(tool, &options) {
            if kind == RuntimeKind::Upscaler
                && self.model.runtime_status(kind) != RuntimeStatus::Ready
            {
                self.model.open_runtime_dialog(kind);
                cx.notify();
                return;
            }
        }
        // Issue #23: gate FFmpeg on the capabilities THIS job needs, not
        // on mere existence. The resolver's reason is shown in the
        // consent dialog.
        let Some(first) = self.model.input_files().first().cloned() else {
            if self.model.submit_staged(&self.engine).is_ok() {
                self.spawn_job_poller(cx);
            }
            cx.notify();
            return;
        };
        let input_ext = first
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        // Mirror the engine's output-extension resolution (phase D:
        // the audio cropper's Save-as option overrides it) so the
        // capability gate checks the encoder the job will actually use.
        let output_ext = if tool.id == "audio-cropper" {
            match options.choice("format", "same").as_str() {
                "same" => input_ext.clone(),
                other => other.to_string(),
            }
        } else if tool.output_format == "same" {
            input_ext.clone()
        } else {
            tool.output_format.to_string()
        };
        let caps = required_caps_for_job(tool, &input_ext, &output_ext, &options);
        if caps.is_empty() {
            // No FFmpeg needed — submit immediately.
            if self.model.submit_staged(&self.engine).is_ok() {
                self.spawn_job_poller(cx);
            }
            cx.notify();
            return;
        }
        // FFmpeg caps needed — resolve off-thread so the UI never blocks
        // on `ffmpeg -version`.
        let tool_id = tool.id.to_string();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { resolve_with_caps(&tool_id, &caps) })
                .await;
            let _ = this.update(cx, |view, cx| match result {
                Ok(_) => {
                    if view.model.submit_staged(&view.engine).is_ok() {
                        view.spawn_job_poller(cx);
                    }
                    cx.notify();
                }
                Err(e) => {
                    let reason = match e {
                        Error::RuntimeRequired { reason, .. } => reason,
                        other => other.to_string(),
                    };
                    view.model
                        .open_runtime_dialog_with_reason(RuntimeKind::Ffmpeg, reason);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Fold engine events into the model while any job is active; stops
    /// itself when the queue drains. Each submission restarts it.
    pub(crate) fn spawn_job_poller(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let active = this
                .update(cx, |view, cx| {
                    let mut changed = false;
                    while let Ok(event) = view.engine_events.try_recv() {
                        view.model.handle_event(&event);
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                    view.model.has_active_jobs()
                })
                .unwrap_or_default();
            if !active {
                break;
            }
        })
        .detach();
    }

    pub(crate) fn cancel_job(&mut self, id: u64, cx: &mut Context<Self>) {
        self.engine.cancel(id);
        cx.notify();
    }
}

/// True when the path's extension (lowercased, no dot) is in `accepted`.
/// Files with no extension are rejected — every tool in the registry
/// declares explicit input formats.
fn path_has_accepted_ext(path: &std::path::Path, accepted: &[&str]) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_lowercase();
    accepted.iter().any(|a| *a == ext)
}
