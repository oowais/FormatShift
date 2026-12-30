//! Issue #20 step 7 spike: GPUI Kit smoke target.
//!
//! Proves gpui-kit 1.2.0 runs on the same single GPUI 0.3.0 runtime the
//! app pins (gpui-kit requires gpui "=0.3.0" exactly), with default
//! features (official backend, no GPUI Fast). Run:
//!
//!   cargo run -p formatshift-app --example kit_smoke
//!
//! A window appears with two Kit labels; close it to end the smoke.

use gpui_kit::{component::label::Label, *};

actions!(kit_smoke, [Quit]);

struct Smoke;

impl Render for Smoke {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .size_full()
            .gap_4()
            .child(Label::new("GPUI Kit smoke — one GPUI 0.3.0 runtime"))
            .child(Label::new("Close this window to end the spike."))
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Smoke))
                .detach_and_log_err(cx);
        });
}
