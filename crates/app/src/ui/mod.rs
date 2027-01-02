//! GPUI view layer. Every module here only draws `AppModel` state and
//! forwards user intent into it — the model (crates/appmodel) is the
//! swappable-UI seam, so replacing GPUI means replacing this directory.

pub(crate) mod assets;
mod command_palette;
mod convert;
mod detail_panel;
mod editor_workspace;
mod runtime_dialog;
mod shell;
mod sidebar;
pub mod theme;
mod tool_grid;
mod tooltip;
mod update_dialog;
