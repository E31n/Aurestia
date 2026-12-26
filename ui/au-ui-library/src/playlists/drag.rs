//! Songs carried inside a playlist to a new place.

use std::rc::Rc;

use au_contracts::engine::Spot;
use au_contracts::ids::PlaylistId;
use au_ui_kit::{Tokens, t};
use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct PlaylistDrag {
    pub id: PlaylistId,
    pub spots: Rc<[Spot]>,
}

pub(super) struct PlaylistDragPreview {
    pub count: usize,
}

impl Render for PlaylistDragPreview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tokens = *Tokens::get(cx);
        div()
            .px(px(10.0))
            .py(px(6.0))
            .rounded(px(8.0))
            .bg(tokens.surface_raised)
            .border_1()
            .border_color(tokens.border_strong)
            .text_color(tokens.ink)
            .text_size(px(13.0))
            .child(t!("kit.drag.count", count = self.count))
    }
}
