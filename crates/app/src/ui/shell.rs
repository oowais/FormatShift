//! Three-region shell (issue #20 items 1/3/11): sidebar + flexible main +
//! conditional inspector, split by GPUI Kit's `ResizablePanelGroup`.
//! Startup and window creation stay in main.rs; region content stays in
//! sidebar.rs / tool_grid.rs / detail_panel.rs.
//!
//! The inspector panel is only visible while a tool is selected — closed,
//! it occupies no space and the center pane keeps the full width. Panel
//! widths live in the `ResizableState` entity held by `AppView`; drag-end
//! sync (content mode, persistence) happens in `on_shell_resized`.
//! Divider hairlines are painted by Kit's resize handles, so region roots
//! no longer draw their own inner borders.

use crate::AppView;
use crate::ui::theme;
use gpui::{Context, IntoElement, Pixels, div, prelude::*, px};
use gpui_kit::component::resizable::{h_resizable, resizable_panel};

impl AppView {
    pub(crate) fn render_shell(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let inspector_open = self.model.selected_tool().is_some();
        let sidebar_w = if self.sidebar_collapsed {
            72.
        } else {
            self.sidebar_expanded_width
        };
        let sidebar = self.render_sidebar(cx);
        let center = self.render_center(cx);
        let inspector = self.render_detail(cx);
        let view = cx.entity().downgrade();

        div()
            .relative()
            .size_full()
            .bg(t.bg)
            .text_color(t.text)
            .child(
                h_resizable("shell")
                    .with_state(&self.shell_state)
                    // Kit fires on_resize on mouse-up only: sync content
                    // mode and persisted widths once per completed drag.
                    .on_resize(move |state, _window, cx| {
                        let sizes = state.read(cx).sizes().clone();
                        let _ = view.update(cx, |this, view_cx| {
                            this.on_shell_resized(&sizes);
                            view_cx.notify();
                        });
                    })
                    .child(
                        resizable_panel()
                            .size(px(sidebar_w))
                            .size_range(px(72.)..px(280.))
                            .fixed()
                            .flex_none()
                            .child(sidebar),
                    )
                    .child(
                        resizable_panel()
                            .size_range(px(240.)..Pixels::MAX)
                            .child(center),
                    )
                    .child(
                        resizable_panel()
                            .size(px(self.inspector_width))
                            .size_range(px(320.)..px(480.))
                            .fixed()
                            .flex_none()
                            .visible(inspector_open)
                            .child(inspector),
                    ),
            )
            .children(self.render_runtime_dialog(cx))
    }
}
