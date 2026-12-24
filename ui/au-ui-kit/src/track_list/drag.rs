//! Songs being carried to a playlist or the queue.

use au_contracts::ids::TrackId;
use gpui_kit::{Context, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::t;
use crate::theme::Tokens;

/// A drag of one or more songs. Drop targets read the ids from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragTracks(pub Vec<TrackId>);

pub(super) struct DragPreview {
    pub count: usize,
}

impl Render for DragPreview {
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
