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

use crate::ui::theme;
use crate::AppView;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::{div, prelude::*, px, Context, IntoElement, KeyDownEvent, Pixels};

impl AppView {
    pub(crate) fn render_shell(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let inspector_open = self.model.selected_tool().is_some();
        let sidebar_w = if self.sidebar_collapsed {
            48.
        } else {
            self.sidebar_expanded_width
        };
        let sidebar = self.render_sidebar(cx);
        // Editor tools get a dedicated workspace center pane (phase A of
        // the editor redesign); everything else keeps the tool grid.
        let center = match self.model.selected_tool() {
            Some(tool) if Self::is_editor_tool(tool) => {
                self.render_editor_workspace(cx).into_any_element()
            }
            _ => self.render_center(cx).into_any_element(),
        };
        let inspector = self.render_detail(cx);
        let view = cx.entity().downgrade();
        // Issue #20 item 12: modal command palette above the shell.
        let palette = self.command_open.then(|| self.render_command_palette(cx));

        div()
            .relative()
            .id("shell-root")
            .track_focus(&self.shell_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                // Ctrl+K toggles the palette from anywhere in the window.
                if event.keystroke.modifiers.control && event.keystroke.key.as_str() == "k" {
                    this.toggle_command_palette(window, cx);
                } else if event.keystroke.key.as_str() == "tab"
                    && !event.keystroke.modifiers.control
                {
                    // Issue #30: GPUI does not bind Tab automatically —
                    // wire Tab / Shift+Tab to the window's focus
                    // navigation so every tab stop (picker, search, tool
                    // grid, Change, Convert, sidebar) is keyboard
                    // reachable. Inner controls that consume Tab keep
                    // their own behavior.
                    if event.keystroke.modifiers.shift {
                        window.focus_prev(cx);
                    } else {
                        window.focus_next(cx);
                    }
                }
            }))
            .size_full()
            .bg(t.bg)
            .text_color(t.text)
            .child(
                h_resizable("shell")
                    .with_state(&self.shell_state)
                    // Kit fires on_resize on mouse-up only: sync content
                    // mode and persisted widths once per completed drag.
                    .on_resize(move |state, window, cx| {
                        // Below the 200px threshold the sidebar is Kit's
                        // 48px icon rail (item 11b): snap the panel so
                        // content and panel widths agree.
                        let w = state.read(cx).sizes().first().copied();
                        if w.is_some_and(|w| f32::from(w) < 200. && w != px(48.)) {
                            state.update(cx, |state, state_cx| {
                                state.resize_panel(0, px(48.), window, state_cx);
                            });
                        }
                        let sizes = state.read(cx).sizes().clone();
                        let _ = view.update(cx, |this, view_cx| {
                            this.on_shell_resized(&sizes);
                            view_cx.notify();
                        });
                    })
                    .child(
                        resizable_panel()
                            .size(px(sidebar_w))
                            .size_range(px(48.)..px(280.))
                            .fixed()
                            .flex_none()
                            // Sidebar-colored so the gap between Kit's
                            // 48px rail and the panel edge stays
                            // invisible while dragging out of the rail.
                            .bg(t.sidebar)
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
            .children(self.render_update_dialog(cx))
            .children(self.render_settings_dialog(cx))
            .children(palette)
    }
}
