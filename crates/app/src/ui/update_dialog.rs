//! Updater UI (issue #12): the update chip in the sidebar footer, the
//! update dialog (download progress, verified install-on-restart) and
//! the settings dialog (auto-check toggle + manual check). All state
//! lives in `appmodel::update`; this module only renders it and forwards
//! intent. Windows-only feature: checks start only on Windows; other
//! platforms update manually (see docs/update.md).

use crate::ui::theme;
use crate::ui::theme::ThemeTokens;
use crate::ui::tooltip::tooltip;
use crate::AppView;
use formatshift_appmodel::update::{CURRENT_VERSION, UPDATE_CHECK_INTERVAL};
use formatshift_appmodel::UpdateState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::Disableable as _;
use gpui_kit::{div, prelude::*, px, Context, FontWeight, IntoElement, WeakEntity};
use std::time::Duration;

/// Manual recovery path when a check or download fails (issue #12: the
/// current version keeps working and a manual link stays available).
const RELEASES_URL: &str = "https://github.com/oowais/FormatShift/releases";

impl AppView {
    /// Sidebar footer chip; `None` when there is nothing to show.
    pub(crate) fn render_update_chip(
        &mut self,
        collapsed: bool,
        t: ThemeTokens,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let (label, color) = match self.model.update_state() {
            UpdateState::Available(info) => (format!("Update {}", info.version), t.primary),
            UpdateState::Downloading { progress, .. } => (
                format!("Downloading {}%", (progress * 100.0).round() as u32),
                t.primary,
            ),
            UpdateState::Ready { info, .. } => (format!("Install {}", info.version), t.ok),
            UpdateState::Failed {
                info: Some(info), ..
            } => (format!("Update {} failed", info.version), t.error),
            UpdateState::Checking { manual: true } => ("Checking…".to_string(), t.text_muted),
            _ => return None,
        };
        let tip = format!("{label} — click for details");
        Some(
            div()
                .id("update-chip")
                .flex()
                .items_center()
                .gap_2()
                .mx_2()
                .px_2()
                .py_1()
                .rounded_md()
                .bg(t.surface_hover)
                .cursor_pointer()
                .hover(|s| s.bg(t.border))
                .child(div().size(px(8.)).rounded_full().bg(color))
                .when(!collapsed, |d| {
                    d.child(div().text_xs().text_color(t.text).child(label))
                })
                .tooltip(tooltip(tip))
                .on_click(cx.listener(|this, _, _, cx| {
                    // Opens the update dialog from either host — sidebar
                    // footer or the settings modal. Close settings so only
                    // one modal is open (the sidebar is occluded while a
                    // modal is up, so the in-modal chip is the way through).
                    this.update_open = true;
                    this.settings_open = false;
                    cx.notify();
                })),
        )
    }

    /// Modal update dialog; `None` when closed. Rendered as a last child
    /// of the root so it floats above the three panes.
    pub(crate) fn render_update_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.update_open {
            return None;
        }
        let state = self.model.update_state().clone();
        if matches!(state, UpdateState::Idle) {
            return None;
        }
        let t = theme::tokens(self.theme_mode);
        let view = cx.entity().downgrade();
        let mut card = dialog_card(t, "App update");

        match state {
            UpdateState::Checking { .. } => {
                card = card.child(muted(t, "Checking for updates…"));
            }
            UpdateState::Available(info) | UpdateState::Later(info) => {
                let jobs_active = self.model.has_active_jobs();
                card = card
                    .child(div().text_sm().child(format!(
                        "FormatShift {} is available — you have {CURRENT_VERSION}.",
                        info.version
                    )))
                    .child(muted(
                        t,
                        "The download is verified against a public key pinned in the app before installation.",
                    ))
                    .when(jobs_active, |c| {
                        c.child(muted(
                            t,
                            "Available once the running conversions finish — updates never interrupt a job.",
                        ))
                    })
                    .child(link_row(
                        t,
                        "update-notes-link",
                        "Release notes",
                        info.notes_url,
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(dialog_button(
                                &view,
                                "update-later",
                                "Later",
                                false,
                                |this, _cx| {
                                    this.model.defer_update();
                                    this.update_open = false;
                                },
                            ))
                            .child(
                                dialog_button(
                                    &view,
                                    "update-download",
                                    "Download",
                                    true,
                                    move |this, cx| {
                                        this.model.download_update();
                                        this.spawn_update_poller(cx);
                                    },
                                )
                                .disabled(jobs_active),
                            ),
                    );
            }
            UpdateState::Downloading { info, progress } => {
                let pct = (progress * 100.0).round() as u32;
                card = card
                    .child(muted(
                        t,
                        &format!("Downloading FormatShift {}… {pct}%", info.version),
                    ))
                    .child(progress_bar(t, progress))
                    .child(div().flex().justify_end().child(dialog_button(
                        &view,
                        "update-cancel",
                        "Cancel",
                        false,
                        |this, _cx| this.model.cancel_update(),
                    )));
            }
            UpdateState::Ready { info, .. } => {
                let blocked = self.model.has_active_jobs();
                card = card
                    .child(div().text_sm().child(format!(
                        "FormatShift {} downloaded and verified.",
                        info.version
                    )))
                    .child(muted(
                        t,
                        if blocked {
                            "Finish the active conversions first — the installer will not interrupt them."
                        } else {
                            "The installer will launch and FormatShift will close so it can replace the app."
                        },
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(dialog_button(
                                &view,
                                "update-ready-later",
                                "Later",
                                false,
                                |this, _cx| this.update_open = false,
                            ))
                            .child(
                                dialog_button(
                                    &view,
                                    "update-install",
                                    "Install & Restart",
                                    true,
                                    |this, cx| this.install_update_and_quit(cx),
                                )
                                .disabled(blocked),
                            ),
                    );
            }
            UpdateState::Failed { message, .. } => {
                card = card
                    .child(div().text_sm().text_color(t.error).child(message))
                    .child(muted(
                        t,
                        "Your current version keeps working. You can also download the installer manually.",
                    ))
                    .child(link_row(
                        t,
                        "update-releases-link",
                        "Open the releases page",
                        Some(RELEASES_URL.to_string()),
                    ))
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(dialog_button(
                                &view,
                                "update-failed-close",
                                "Close",
                                false,
                                |this, _cx| {
                                    this.model.clear_update_status();
                                    this.update_open = false;
                                },
                            ))
                            .child(dialog_button(
                                &view,
                                "update-retry",
                                "Retry",
                                true,
                                move |this, cx| {
                                    this.model.retry_update();
                                    this.spawn_update_poller(cx);
                                },
                            )),
                    );
            }
            UpdateState::UpToDate => {
                card = card
                    .child(div().text_sm().child(format!(
                        "You're up to date — FormatShift {CURRENT_VERSION}."
                    )))
                    .child(div().flex().justify_end().child(dialog_button(
                        &view,
                        "update-uptodate-close",
                        "Close",
                        false,
                        |this, _cx| {
                            this.model.clear_update_status();
                            this.update_open = false;
                        },
                    )));
            }
            UpdateState::Idle => unreachable!("filtered above"),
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

    /// Settings dialog (gear icon in the sidebar footer): auto-check
    /// toggle, current version, live update status and a manual check.
    pub(crate) fn render_settings_dialog(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        if !self.settings_open {
            return None;
        }
        let t = theme::tokens(self.theme_mode);
        let view = cx.entity().downgrade();
        let busy = self.model.update_busy() || self.model.has_active_jobs();
        let status_text = match self.model.update_state() {
            UpdateState::Idle => "Not checked yet".to_string(),
            UpdateState::Checking { .. } => "Checking for updates…".to_string(),
            UpdateState::Available(info) => {
                format!("Version {} available", info.version)
            }
            UpdateState::Later(info) => format!("Version {} deferred", info.version),
            UpdateState::Downloading { progress, .. } => {
                format!("Downloading {}%", (progress * 100.0).round() as u32)
            }
            UpdateState::Ready { info, .. } => {
                format!("Version {} ready to install", info.version)
            }
            UpdateState::Failed { message, .. } => format!("Update failed: {message}"),
            UpdateState::UpToDate => format!("You're up to date ({CURRENT_VERSION})"),
        };
        let switch_view = view.clone();
        let auto = self.auto_check_updates;
        // The same update chip as the sidebar footer, so the update action
        // is reachable from both places (maintainer request). Clicking it
        // closes this dialog and opens the update dialog.
        let chip = self.render_update_chip(false, t, cx);

        let card = dialog_card(t, "Settings")
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(div().text_sm().child("Check for updates automatically"))
                    .child(
                        Switch::new("settings-auto-check")
                            .checked(auto)
                            .accessibility_label("Check for updates automatically")
                            .on_change(move |requested, _, cx| {
                                let _ = switch_view.update(cx, |this, view_cx| {
                                    this.auto_check_updates = *requested;
                                    this.persist_ui_prefs();
                                    if *requested {
                                        this.start_background_update_check(view_cx);
                                    }
                                    view_cx.notify();
                                });
                            }),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(format!(
                        "Checks at startup and every {} hours while the app is open.",
                        UPDATE_CHECK_INTERVAL.as_secs() / 3600
                    )),
            )
            .child(settings_row(
                "Current version",
                div().text_sm().text_color(t.text_muted).child(CURRENT_VERSION),
            ))
            .child(settings_row(
                "Update status",
                div().text_sm().text_color(t.text_muted).child(status_text),
            ))
            .children(chip)
            .child(div().text_xs().text_color(t.text_muted).child(
                "Update checks contact GitHub only. No telemetry — your files never leave this machine.",
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(dialog_button(
                        &view,
                        "settings-close",
                        "Close",
                        false,
                        |this, _cx| this.settings_open = false,
                    ))
                    .child(
                        dialog_button(
                            &view,
                            "settings-check-now",
                            "Check now",
                            true,
                            move |this, cx| {
                                this.model.check_for_updates(true);
                                this.spawn_update_poller(cx);
                            },
                        )
                        .disabled(busy),
                    ),
            );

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

    /// Poll the model's background update task until it finishes.
    pub(crate) fn spawn_update_poller(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let active = this
                    .update(cx, |view, cx| {
                        view.model.poll_update();
                        cx.notify();
                        view.model.update_busy()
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

    /// Background update check at startup (issue #12): Windows only,
    /// non-blocking, and only when the setting is enabled. Called from
    /// main, not from `AppView::new`, so headless tests never touch the
    /// network.
    pub(crate) fn start_background_update_check(&mut self, cx: &mut Context<Self>) {
        if !self.auto_check_updates || !cfg!(windows) {
            return;
        }
        self.model.check_for_updates(false);
        self.spawn_update_poller(cx);
    }

    /// Periodic update checks while the app stays open (issue #12
    /// follow-up): wakes every 5 minutes and starts a silent check when
    /// the model says one is due (interval, no active jobs, no update
    /// flow in progress). Windows only and setting-gated, re-evaluated
    /// at each wake so the Settings toggle takes effect live. Started
    /// once from main; exits when the view is gone.
    pub(crate) fn spawn_update_scheduler(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_secs(300))
                .await;
            let alive = this
                .update(cx, |view, cx| {
                    if view.auto_check_updates
                        && cfg!(windows)
                        && view.model.update_check_due(UPDATE_CHECK_INTERVAL)
                    {
                        view.model.check_for_updates(false);
                        view.spawn_update_poller(cx);
                    }
                })
                .is_ok();
            if !alive {
                break;
            }
        })
        .detach();
    }

    /// Launch the verified installer and quit so it can replace the app
    /// (issue #12: install on restart). No-op unless a verified package
    /// is ready and no active job would be interrupted.
    pub(crate) fn install_update_and_quit(&mut self, cx: &mut Context<Self>) {
        let Some((info, path)) = self
            .model
            .ready_install()
            .map(|(i, p)| (i.clone(), p.to_path_buf()))
        else {
            return;
        };
        #[cfg(windows)]
        {
            let args: Vec<&str> = info
                .installer_arguments
                .as_deref()
                .unwrap_or("/SILENT /SP- /NOICONS")
                .split_whitespace()
                .collect();
            match std::process::Command::new(&path).args(&args).spawn() {
                Ok(_) => cx.quit(),
                Err(e) => {
                    self.model
                        .fail_update(format!("could not launch the installer: {e}"));
                    cx.notify();
                }
            }
        }
        #[cfg(not(windows))]
        {
            let _ = (info, path);
        }
    }
}

fn dialog_card(t: ThemeTokens, title: &'static str) -> gpui_kit::Div {
    div()
        .w(px(440.))
        .rounded_lg()
        .bg(t.surface)
        .border_1()
        .border_color(t.border)
        .p_6()
        .flex()
        .flex_col()
        .gap_4()
        .child(div().text_lg().font_weight(FontWeight::BOLD).child(title))
}

fn muted(t: ThemeTokens, text: &str) -> gpui_kit::Div {
    div()
        .text_sm()
        .text_color(t.text_muted)
        .child(text.to_string())
}

fn progress_bar(t: ThemeTokens, progress: f32) -> gpui_kit::Div {
    // Same fixed-width fill as the runtime dialog (card 440 - padding).
    div()
        .w_full()
        .h(px(8.))
        .rounded_md()
        .overflow_hidden()
        .bg(t.border)
        .child(
            div()
                .h_full()
                .w(px(392.0 * progress.clamp(0.0, 1.0)))
                .rounded_md()
                .bg(t.primary),
        )
}

fn settings_row(label: &'static str, control: impl IntoElement) -> gpui_kit::Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(div().text_sm().child(label))
        .child(control)
}

fn link_row(
    t: ThemeTokens,
    id: &'static str,
    label: &'static str,
    url: Option<String>,
) -> impl IntoElement {
    let url = url.unwrap_or_else(|| RELEASES_URL.to_string());
    div()
        .id(id)
        .text_sm()
        .text_color(t.primary)
        .cursor_pointer()
        .hover(|s| s.underline())
        .child(label)
        .on_click(move |_, _, cx| cx.open_url(&url))
}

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
