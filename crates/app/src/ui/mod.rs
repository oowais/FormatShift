//! GPUI view layer. Every module here only draws `AppModel` state and
//! forwards user intent into it — the model (crates/appmodel) is the
//! swappable-UI seam, so replacing GPUI means replacing this directory.

pub mod theme;
pub(crate) mod assets;
mod command_palette;
mod detail_panel;
mod runtime_dialog;
mod shell;
mod sidebar;
mod tool_grid;
mod tooltip;
