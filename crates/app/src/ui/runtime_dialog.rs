//! Runtime download consent dialog (issue #17).
//!
//! The app is offline-first: no network access happens without explicit
//! user consent. This dialog is the only place a runtime download can
//! start — Confirm phase explains what will be downloaded and from
//! where, Progress shows cancellable progress, Error surfaces readable
//! failures with a retry path.

use crate::ui::theme;
use crate::AppView;
use formatshift_appmodel::{DialogPhase, RuntimeKind};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::{div, prelude::*, px, Context, FontWeight, IntoElement, WeakEntity};
use std::time::Duration;

impl AppView {
    /// Overlay dialog; `None` when no runtime dialog is open. Rendered as
    /// the last child of the root so it floats above the three panes.
    pub(crate) fn render_runtime_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let kind = self.model.runtime_dialog()?;
        let phase = self.model.dialog_phase()?;
        let t = theme::tokens(self.theme_mode);
        let view = cx.entity().downgrade();

        let title = match kind {
            RuntimeKind::Ffmpeg => "FFmpeg runtime",
            RuntimeKind::Upscaler => "AI upscaler runtime",
        };

        let mut card = div()
            .w(px(440.))
            .rounded_lg()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .p_6()
            .flex()
            .flex_col()
            .gap_4()
            .child(div().text_lg().font_weight(FontWeight::BOLD).child(title));

        // Issue #23: show why this runtime is needed when job-level
        // gating opened the dialog.
        let reason = self.model.dialog_reason().map(str::to_string);
        if let Some(reason) = reason {
            card = card.child(div().text_sm().text_color(t.text_muted).child(reason));
        }

        match phase {
            DialogPhase::Confirm => {
                card = card
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(confirm_body(kind)),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(dialog_button(
                                &view,
                                "runtime-cancel",
                                "Cancel",
                                false,
                                |this, _cx| this.model.close_runtime_dialog(),
                            ))
                            .child(dialog_button(
                                &view,
                                "runtime-confirm",
                                "Download",
                                true,
                                move |this, cx| {
                                    this.model.begin_download(kind);
                                    this.spawn_download_poller(cx);
                                },
                            )),
                    );
            }
            DialogPhase::Progress => {
                let progress = self.model.download_progress();
                let pct = (progress * 100.0).round() as u32;
                card = card
                    .child(
                        div()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(format!("Downloading {title}… {pct}%")),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(8.))
                            .rounded_md()
                            .overflow_hidden()
                            .bg(t.border)
                            .child(
                                div()
                                    .h_full()
                                    .w(px(392.0 * progress))
                                    .rounded_md()
                                    .bg(t.primary),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_muted)
                            .child("Verified against a pinned SHA-256 checksum. Cancel discards the partial download."),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .child(dialog_button(
                                &view,
                                "runtime-cancel-download",
                                "Cancel",
                                false,
                                |this, _cx| this.model.cancel_download(),
                            )),
                    );
            }
            DialogPhase::Error => {
                let message = self
                    .model
                    .download_error()
                    .unwrap_or("Unknown error")
                    .to_string();
                card = card
                    .child(div().text_sm().text_color(t.error).child(message))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(dialog_button(
                                &view,
                                "runtime-error-close",
                                "Close",
                                false,
                                |this, _cx| this.model.close_runtime_dialog(),
                            ))
                            .child(dialog_button(
                                &view,
                                "runtime-error-retry",
                                "Retry",
                                true,
                                move |this, cx| {
                                    this.model.begin_download(kind);
                                    this.spawn_download_poller(cx);
                                },
                            )),
                    );
            }
        }

        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .bg(t.scrim)
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        )
    }

    /// Background capability probe (issue #23): the sidebar dot should
    /// reflect a *usable* FFmpeg, not just an existing one. `resolve_any`
    /// runs the binary, so it must stay off the foreground thread.
    pub(crate) fn spawn_ffmpeg_probe(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let usable = cx
                .background_executor()
                .spawn(async move { formatshift_core::runtime::resolve_any().is_ok() })
                .await;
            let _ = this.update(cx, |view, cx| {
                view.model.apply_ffmpeg_probe(usable);
                cx.notify();
            });
        })
        .detach();
    }

    /// Poll the model's background download until it finishes, folding
    /// progress and the final result into view state.
    pub(crate) fn spawn_download_poller(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let active = this
                    .update(cx, |view, cx| {
                        if view.model.poll_download() {
                            // Install just finished: re-probe usability in
                            // the background (issue #23).
                            view.spawn_ffmpeg_probe(cx);
                        }
                        cx.notify();
                        view.model.download_active()
                    })
                    // View was dropped (window closed): stop polling.
                    .unwrap_or_default();
                if !active {
                    break;
                }
            }
        })
        .detach();
    }
}

fn confirm_body(kind: RuntimeKind) -> &'static str {
    match kind {
        RuntimeKind::Ffmpeg => {
            "FormatShift needs FFmpeg to convert files. With your permission it will be downloaded once from the official FFmpeg distributor, verified against a pinned SHA-256 checksum, and stored in your user data folder. It stays installed across app updates. Your files are never uploaded."
        }
        RuntimeKind::Upscaler => {
            "The AI upscaler (Real-ESRGAN) and its model will be downloaded once from the official distributor, verified against a pinned SHA-256 checksum, and stored in your user data folder. It stays installed across app updates. Your images are never uploaded."
        }
    }
}

/// Text buttons (issue #20 item 12b): Kit `Button` — primary for the
/// affirmative action, outline for the quiet one. Kit handlers are
/// plain closures, so the view is captured weakly.
fn dialog_button(
    view: &WeakEntity<AppView>,
    id: &'static str,
    label: &'static str,
    primary: bool,
    on_click: impl Fn(&mut AppView, &mut Context<AppView>) + 'static,
) -> Button {
    let view = view.clone();
    let button = Button::new(id).label(label);
    let button = if primary {
        button.primary()
    } else {
        button.outline()
    };
    button.on_click(move |_, _, cx| {
        let _ = view.update(cx, |this, view_cx| {
            on_click(this, view_cx);
            view_cx.notify();
        });
    })
}
