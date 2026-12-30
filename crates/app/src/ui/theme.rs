//! Theme constants — spec section 7, dark first.
//! Functions, not consts: gpui's `rgb()` is not a const fn.

use gpui::{rgb, Rgba};

pub fn bg() -> Rgba {
    rgb(0x0e0e12)
}
pub fn surface() -> Rgba {
    rgb(0x17171d)
}
pub fn surface_hover() -> Rgba {
    rgb(0x1f1f27)
}
pub fn accent() -> Rgba {
    rgb(0x7c3aed)
}
pub fn text() -> Rgba {
    rgb(0xf4f4f5)
}
pub fn text_muted() -> Rgba {
    rgb(0x8b8b96)
}
pub fn border() -> Rgba {
    rgb(0x26262e)
}
pub fn error() -> Rgba {
    rgb(0xf87171)
}
pub fn ok() -> Rgba {
    rgb(0x4ade80)
}
