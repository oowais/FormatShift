//! Ctrl+K command palette (issue #20 item 12): Kit `Command` hosted in a
//! modal overlay above the shell. Entries build from the tool registry,
//! grouped by category, with format keywords ("mov to mp4", input and
//! output formats). Match highlighting and row virtualization are Kit's;
//! `CommandState` lives in `AppView` — UI-only state, never in the core.
//!
//! Keyboard: Ctrl+K toggles (shell root handler), Up/Down navigate,
//! Enter confirms (SelectTool), Escape clears the query first and
//! dismisses on the second press (Kit's Cancel handling + `on_cancel`).

use crate::ui::theme;
use crate::AppView;
use formatshift_core::registry::tools_by_category;
use formatshift_core::types::Category;
use gpui_kit::component::command::{Command, CommandGroup, CommandItem};
use gpui_kit::component::{Icon, IndexPath};
use gpui_kit::{div, prelude::*, px, Context, IntoElement};

/// One palette row before Kit rendering. Kept separate from
/// `CommandItem` so `on_confirm` can resolve an `IndexPath` back to a
/// tool id through the same deterministic registry order.
struct PaletteEntry {
    tool_id: &'static str,
    label: String,
    icon: &'static str,
    keywords: Vec<String>,
}

fn category_icon(category: Category) -> &'static str {
    match category {
        Category::Video => "formatshift/icons/video.svg",
        Category::Audio => "icons/mic.svg",
        Category::Image => "formatshift/icons/image.svg",
        Category::Documents => "icons/file-text.svg",
        Category::Editors => "formatshift/icons/scissors.svg",
        Category::Utils => "icons/settings.svg",
    }
}

impl AppView {
    /// Registry-ordered palette model: one group per non-empty category.
    /// The render and the confirm handler both rebuild this, so an
    /// IndexPath's section/row always resolve to the same tool.
    fn palette_groups(&self) -> Vec<(String, Vec<PaletteEntry>)> {
        Category::ALL
            .iter()
            .map(|category| {
                let entries: Vec<PaletteEntry> = tools_by_category(*category)
                    .into_iter()
                    .map(|tool| {
                        let mut keywords: Vec<String> = tool
                            .input_formats
                            .iter()
                            .map(|format| format.to_string())
                            .collect();
                        // Editors keep the input format ("same" sentinel);
                        // "x to same" would be noise in search.
                        if tool.output_format != "same" {
                            keywords.push(tool.output_format.to_string());
                            keywords.extend(
                                tool.input_formats
                                    .iter()
                                    .map(|format| format!("{format} to {}", tool.output_format)),
                            );
                        }
                        PaletteEntry {
                            tool_id: tool.id,
                            label: tool.title.to_string(),
                            icon: category_icon(*category),
                            keywords,
                        }
                    })
                    .collect();
                (category.label().to_string(), entries)
            })
            .filter(|(_, entries)| !entries.is_empty())
            .collect()
    }

    pub(crate) fn render_command_palette(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme::tokens(self.theme_mode);
        let view = cx.entity().downgrade();

        let mut command = Command::new(&self.command_state)
            .placeholder("Search tools, like \"mov to mp4\"")
            .aria_label("Command palette")
            .highlight_matches(true)
            .max_h(px(400.))
            .empty(move |state, _, cx| {
                let query = state.query(cx);
                div()
                    .p_4()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(format!("No tools match \"{query}\""))
            });

        for (label, entries) in self.palette_groups() {
            let group = CommandGroup::new()
                .label(label)
                .items(entries.into_iter().map(|entry| {
                    CommandItem::new()
                        .label(entry.label)
                        .icon(Icon::default().path(entry.icon))
                        .keywords(entry.keywords)
                }));
            command = command.group(group);
        }

        let confirm_view = view.clone();
        command = command.on_confirm(move |path: IndexPath, window, cx| {
            let _ = confirm_view.update(cx, |this, view_cx| {
                let tool_id = this
                    .palette_groups()
                    .get(path.section)
                    .and_then(|(_, entries)| entries.get(path.row))
                    .map(|entry| entry.tool_id);
                if let Some(tool_id) = tool_id {
                    // SelectTool intent (issue #20 item 7 contract).
                    this.model.set_category(None);
                    this.model.select_tool(Some(tool_id));
                }
                this.close_command_palette(window, view_cx);
            });
        });

        let cancel_view = view.clone();
        command = command.on_cancel(move |window, cx| {
            let _ = cancel_view.update(cx, |this, view_cx| {
                this.close_command_palette(window, view_cx);
            });
        });

        // Modal overlay. The palette paints its own frame (Kit popover
        // colors, mapped to our tokens); the scrim click dismisses, and
        // clicks inside the panel stop propagation so they don't.
        div()
            .id("command-overlay")
            .absolute()
            .inset_0()
            .bg(t.scrim)
            .flex()
            .justify_center()
            .items_start()
            .pt(px(96.))
            .on_click(cx.listener(|this, _, window, cx| {
                this.close_command_palette(window, cx);
            }))
            .child(
                div()
                    .id("command-panel")
                    .w(px(560.))
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
                    .child(command),
            )
    }
}
