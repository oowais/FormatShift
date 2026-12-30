//! Three-region shell (issue #20 items 1/3): sidebar + flexible main +
//! conditional inspector. Startup and window creation stay in main.rs;
//! region content stays in sidebar.rs / tool_grid.rs / detail_panel.rs.
//!
//! The inspector is only rendered while a tool is selected — closed, it
//! occupies no space and the center pane keeps the full width.

use crate::AppView;
use crate::ui::theme;
use gpui::{Context, IntoElement, div, prelude::*};

impl AppView {
    pub(crate) fn render_shell(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let sidebar = self.render_sidebar(cx);
        let center = self.render_center(cx);
        let inspector = if self.model.selected_tool().is_some() {
            Some(self.render_detail(cx))
        } else {
            None
        };

        div()
            .relative()
            .size_full()
            .bg(t.bg)
            .text_color(t.text)
            .child(
                div()
                    .flex()
                    .size_full()
                    .child(sidebar)
                    .child(center)
                    .children(inspector),
            )
            .children(self.render_runtime_dialog(cx))
    }
}
