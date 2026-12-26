//! Songs being carried to a playlist or the queue.

use std::rc::Rc;

use au_contracts::engine::{PlayTarget, QueryResult, TrackSort};
use gpui_kit::component::{
    WindowExt,
    notification::{Notification, NotificationType},
};
use gpui_kit::{App, Context, IntoElement, ParentElement, Render, Styled, Window, div, px};

use super::{pages::PAGE_SIZE, source::PageSource};
use crate::theme::Tokens;
use crate::{UiCx, t};

/// A selection shared by menus and drop targets. Offscreen rows are read only on use.
#[derive(Clone)]
pub struct DragTracks {
    pub(super) count: usize,
    pub(super) target: Target,
}

#[derive(Clone)]
pub(super) enum Target {
    Ready(PlayTarget),
    Rows {
        source: Rc<dyn PageSource>,
        sort: TrackSort,
        revision: u64,
        total: u32,
        rows: Rc<[usize]>,
    },
}

impl DragTracks {
    /// Apply the operation once, only if every selected row can still be read.
    pub fn with_target(
        &self,
        ui: &UiCx,
        window: &mut Window,
        cx: &mut App,
        apply: impl FnOnce(PlayTarget, UiCx, &mut Window, &mut App) + 'static,
    ) {
        if self.count == 0 {
            return;
        }
        let ui = ui.clone();
        let (source, sort, revision, total, rows) = match self.target.clone() {
            Target::Ready(what) => return apply(what, ui, window, cx),
            Target::Rows {
                source,
                sort,
                revision,
                total,
                rows,
            } => (source, sort, revision, total, rows),
        };
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            let target = read_rows(&ui, source.as_ref(), sort, revision, total, &rows).await;
            let _ = handle.update(cx, |_, window, cx| {
                if let Some(what) = target {
                    apply(what, ui, window, cx);
                } else {
                    window.push_notification(
                        Notification::new()
                            .with_type(NotificationType::Warning)
                            .message(t!("kit.selection-incomplete")),
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}

async fn read_rows(
    ui: &UiCx,
    source: &dyn PageSource,
    sort: TrackSort,
    revision: u64,
    total: u32,
    rows: &[usize],
) -> Option<PlayTarget> {
    let current = || ui.engine.slices().library.borrow().revision == revision;
    let mut ids = Vec::with_capacity(rows.len());
    // Rows are sorted once when the selection changes. Hold at most one page of metadata.
    for group in rows.chunk_by(|a, b| a / PAGE_SIZE as usize == b / PAGE_SIZE as usize) {
        if !current() {
            return None;
        }
        let offset = u32::try_from(group[0]).ok()? / PAGE_SIZE * PAGE_SIZE;
        let QueryResult::Tracks(page) = ui.engine.query(source.query(sort, offset, PAGE_SIZE)).await.ok()? else {
            return None;
        };
        if page.total != total || page.offset != offset {
            return None;
        }
        for row in group {
            ids.push(page.items.get(row - offset as usize)?.id);
        }
    }
    (current() && !ids.is_empty()).then_some(PlayTarget::Tracks(ids))
}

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
