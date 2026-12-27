//! Songs being carried to a playlist or the queue.

use std::collections::BTreeMap;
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
        base: usize,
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
        let (source, sort, revision, total, base, rows) = match self.target.clone() {
            Target::Ready(what) => return apply(what, ui, window, cx),
            Target::Rows {
                source,
                sort,
                revision,
                total,
                base,
                rows,
            } => (source, sort, revision, total, base, rows),
        };
        let handle = window.window_handle();
        cx.spawn(async move |cx| {
            let target = read_rows(&ui, source.as_ref(), sort, revision, total, base, &rows).await;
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
    base: usize,
    rows: &[usize],
) -> Option<PlayTarget> {
    let current = || ui.engine.slices().library.borrow().revision == revision;
    // Fetch each page once, even when the picks alternate between distant pages.
    // The output positions belong to the selection, not the page traversal.
    let mut pages = BTreeMap::<_, Vec<_>>::new();
    for (position, &row) in rows.iter().enumerate() {
        let row = u32::try_from(base + row).ok()?;
        let offset = row / PAGE_SIZE * PAGE_SIZE;
        pages
            .entry(offset)
            .or_default()
            .push((position, (row - offset) as usize));
    }
    let mut ids = vec![None; rows.len()];
    for (offset, group) in pages {
        if !current() {
            return None;
        }
        let QueryResult::Tracks(page) = ui.engine.query(source.query(sort, offset, PAGE_SIZE)).await.ok()? else {
            return None;
        };
        if page.total != total || page.offset != offset {
            return None;
        }
        for (position, index) in group {
            ids[position] = Some(page.items.get(index)?.id);
        }
    }
    if !current() || ids.is_empty() {
        return None;
    }
    Some(PlayTarget::Tracks(ids.into_iter().collect::<Option<_>>()?))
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
