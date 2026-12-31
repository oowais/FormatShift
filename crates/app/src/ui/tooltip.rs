//! Shared tooltip helper. GPUI tooltips are views: `AnyView` wraps an
//! entity, so the content is a small `Render` impl built per hover.

use crate::ui::theme::ThemeTokens;
use gpui::{div, prelude::*, AnyView, App, AppContext, Context, IntoElement, Render, Window};

struct Tooltip {
    text: String,
    tokens: ThemeTokens,
}

impl Render for Tooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.tokens;
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(t.surface)
            .border_1()
            .border_color(t.border)
            .text_xs()
            .text_color(t.text)
            .child(self.text.clone())
    }
}

pub(crate) fn tooltip(text: String, t: ThemeTokens) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, app| {
        AnyView::from(app.new(|_| Tooltip {
            text: text.clone(),
            tokens: t,
        }))
    }
}
