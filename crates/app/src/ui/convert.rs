//! Conversion-flow wiring (the app actually converting files): native
//! file/folder pickers, job submission with runtime-consent gating, and
//! the engine-event poller that folds job progress into the model. The
//! panel itself lives in detail_panel.rs; all state lives in the model.

use crate::AppView;
use formatshift_appmodel::{required_runtimes, RuntimeStatus};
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
                let _ = this.update(cx, |view, cx| {
                    view.model.set_input_files(paths);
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
    /// file only.
    pub(crate) fn stage_dropped_files(
        &mut self,
        paths: Vec<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let multiple = self
            .model
            .selected_tool()
            .map(|t| t.accepts_multi_input())
            .unwrap_or(false);
        let mut files: Vec<_> = paths.into_iter().filter(|p| p.is_file()).collect();
        if !multiple {
            files.truncate(1);
        }
        if files.is_empty() {
            self.model.set_submit_error(Some(
                "No files in the drop — drop files, not folders".to_string(),
            ));
        } else {
            self.model.set_input_files(files);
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
    /// the user re-clicks Convert once it is installed.
    pub(crate) fn submit_jobs(&mut self, cx: &mut Context<Self>) {
        let Some(tool) = self.model.selected_tool() else {
            return;
        };
        let options = self.model.options_for(tool);
        for kind in required_runtimes(tool, &options) {
            if self.model.runtime_status(kind) != RuntimeStatus::Ready {
                self.model.open_runtime_dialog(kind);
                cx.notify();
                return;
            }
        }
        if self.model.submit_staged(&self.engine).is_ok() {
            self.spawn_job_poller(cx);
        }
        // Failures surface as model.submit_error in the panel.
        cx.notify();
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
