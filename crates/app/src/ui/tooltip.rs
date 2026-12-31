//! Tooltip builder for GPUI's native `.tooltip(...)` slot (issue #20
//! item 13). Content is Kit's `Tooltip`, styled from the mapped global
//! theme — the custom tooltip view and its per-call ThemeTokens are
//! removed now that Kit has component parity.

use gpui_kit::{AnyView, App, Window};
use gpui_kit::component::tooltip::Tooltip;

pub(crate) fn tooltip(text: String) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}
