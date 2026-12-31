//! The rows of the queue: sections, skeletons, and where the list stands while they change.

use std::ops::Range;
use std::sync::Arc;

use au_contracts::engine::{ItemOrigin, QueueItem};
use au_ui_kit::t;
use gpui_kit::{Context, SharedString, point, px};

use super::{QueueView, ROW_HEIGHT};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Section {
    Played,
    NowPlaying,
    NextInQueue,
    NextFrom,
    Autoplay,
    UpNext,
}

impl Section {
    fn of(origin: ItemOrigin) -> Self {
        match origin {
            ItemOrigin::UserNext => Self::NextInQueue,
            ItemOrigin::Context => Self::NextFrom,
            ItemOrigin::Autoplay => Self::Autoplay,
            _ => Self::UpNext,
        }
    }

    pub(super) fn label(self) -> SharedString {
        match self {
            Self::Played => t!("queue.section-played"),
            Self::NowPlaying => t!("queue.section-now-playing"),
            Self::NextInQueue => t!("queue.section-next-in-queue"),
            Self::NextFrom => t!("queue.section-next-from"),
            Self::Autoplay => t!("queue.section-autoplay"),
            Self::UpNext => t!("queue.section-up-next"),
        }
    }
}

#[derive(Clone)]
pub(super) enum Row {
    Header(Section),
    Item {
        index: u32,
        item: Arc<QueueItem>,
        current: bool,
    },
    Skeleton {
        index: u32,
    },
}

impl Row {
    pub(super) fn item_index(&self) -> Option<u32> {
        match self {
            Self::Header(_) => None,
            Self::Item { index, .. } | Self::Skeleton { index } => Some(*index),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Selection {
    pub ordinal: u32,
    pub index: u32,
}

impl Selection {
    // A revision evicts the page before its replacement arrives. Keep the
    // ordinal through that gap, but never select a replacement at this index.
    pub(super) fn reconcile(self, rows: &[Row]) -> Option<Self> {
        let mut loading = false;
        for row in rows {
            match row {
                Row::Item { index, item, .. } if item.ordinal == self.ordinal => {
                    return Some(Self { index: *index, ..self });
                }
                Row::Skeleton { index } if *index == self.index => loading = true,
                _ => {}
            }
        }
        loading.then_some(self)
    }
}

struct Anchor {
    ordinal: Option<u32>,
    index: u32,
    y: f32,
}

impl QueueView {
    pub(super) fn build_rows(&self) -> Vec<Row> {
        let slice = &self.slice;
        let active_view = self.viewed == slice.active;
        let optimistic = self
            .optimistic
            .as_ref()
            .filter(|optimistic| optimistic.queue == self.viewed);
        let (total, place, current_ordinal) = if let Some(optimistic) = optimistic {
            (
                optimistic.slots.len() as u32,
                optimistic.current_index,
                optimistic.current_ordinal,
            )
        } else if active_view {
            let has_current = slice.current.is_some() && slice.place.is_some();
            (
                slice.count,
                if has_current { slice.place } else { None },
                slice.current.as_ref().map(|item| item.ordinal),
            )
        } else {
            let total = slice
                .queues
                .iter()
                .find(|queue| queue.id == self.viewed)
                .map(|queue| queue.count)
                .or_else(|| self.pager.total())
                .unwrap_or(0);
            (total, None, None)
        };
        let item_at = |index: u32| -> Option<Arc<QueueItem>> {
            if let Some(optimistic) = optimistic {
                return optimistic.slots.get(index as usize).cloned().flatten();
            }
            if active_view {
                if let Some(current) = &slice.current
                    && place == Some(index)
                {
                    return Some(Arc::new(current.clone()));
                }
                if let Some(p) = place
                    && index > p
                {
                    let offset = (index - p - 1) as usize;
                    if let Some(item) = slice.next.get(offset) {
                        return Some(Arc::new(item.clone()));
                    }
                }
            }
            self.pager.item(index)
        };
        let current_index = if current_ordinal.is_some() { place } else { None };
        let mut rows = Vec::with_capacity(total as usize + 4);
        let mut played = false;
        let mut upcoming: Option<Section> = None;
        for index in 0..total {
            if let Some(p) = current_index {
                if index < p {
                    if !played {
                        rows.push(Row::Header(Section::Played));
                        played = true;
                    }
                    match item_at(index) {
                        Some(item) => rows.push(Row::Item {
                            index,
                            item,
                            current: false,
                        }),
                        None => rows.push(Row::Skeleton { index }),
                    }
                    continue;
                }
                if index == p {
                    rows.push(Row::Header(Section::NowPlaying));
                    match item_at(index) {
                        Some(item) => rows.push(Row::Item {
                            index,
                            item,
                            current: true,
                        }),
                        None => rows.push(Row::Skeleton { index }),
                    }
                    upcoming = None;
                    continue;
                }
            }
            match item_at(index) {
                Some(item) => {
                    let section = Section::of(item.origin);
                    if upcoming != Some(section) {
                        rows.push(Row::Header(section));
                        upcoming = Some(section);
                    }
                    rows.push(Row::Item {
                        index,
                        item,
                        current: false,
                    });
                }
                None => rows.push(Row::Skeleton { index }),
            }
        }
        rows
    }

    pub(super) fn reset_rows(&mut self) {
        self.rows = self.build_rows();
    }

    pub(super) fn rebuild_rows(&mut self) {
        let anchor = self.anchor();
        self.rows = self.build_rows();
        self.restore_anchor(anchor);
    }

    pub(super) fn total(&self) -> u32 {
        if self.viewed == self.slice.active {
            self.slice.count
        } else {
            self.slice
                .queues
                .iter()
                .find(|queue| queue.id == self.viewed)
                .map(|queue| queue.count)
                .or_else(|| self.pager.total())
                .unwrap_or(0)
        }
    }

    pub(super) fn open_scroll_target(&self) -> Option<usize> {
        if self.rows.is_empty() {
            return None;
        }
        let current = self
            .rows
            .iter()
            .position(|row| matches!(row, Row::Item { current: true, .. }));
        Some(match current {
            Some(row) => {
                let after_header = row > 0
                    && self
                        .rows
                        .get(row - 1)
                        .is_some_and(|row| matches!(row, Row::Header(Section::NowPlaying)));
                if after_header { row - 1 } else { row }
            }
            None => 0,
        })
    }

    pub(super) fn sanitize_selection(&mut self) {
        self.selected = self.selected.and_then(|selection| selection.reconcile(&self.rows));
    }

    pub(super) fn visible_rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if range.len() <= 1 && self.rows.len() > 1 {
            return;
        }
        let mut items: Option<(u32, u32)> = None;
        if let Some(rows) = self.rows.get(range) {
            for row in rows {
                if let Some(index) = row.item_index() {
                    items = Some(match items {
                        Some((start, end)) => (start.min(index), end.max(index + 1)),
                        None => (index, index + 1),
                    });
                }
            }
        }
        let Some((start, end)) = items else {
            return;
        };
        let pages = self.pager.visible_changed(start..end);
        for page in pages {
            self.request_page(page, cx);
        }
    }

    fn anchor(&self) -> Option<Anchor> {
        let (viewport, offset) = {
            let handle = self.scroll.0.borrow();
            (
                handle.base_handle.bounds().size.height.as_f32(),
                handle.base_handle.offset().y.as_f32(),
            )
        };
        if viewport <= 0.0 || self.rows.is_empty() {
            return None;
        }
        let scrolled = -offset;
        if scrolled < 0.0 {
            return None;
        }
        let top_row = if scrolled > 0.0 {
            (scrolled / ROW_HEIGHT).floor() as usize
        } else {
            0
        };
        let start = top_row.min(self.rows.len().saturating_sub(1));
        let (row_ix, ordinal, index) = self
            .rows
            .iter()
            .enumerate()
            .skip(start)
            .find_map(|(ix, row)| match row {
                Row::Item { index, item, .. } => Some((ix, Some(item.ordinal), *index)),
                Row::Skeleton { index } => Some((ix, None, *index)),
                Row::Header(_) => None,
            })?;
        Some(Anchor {
            ordinal,
            index,
            y: row_ix as f32 * ROW_HEIGHT - scrolled,
        })
    }

    fn restore_anchor(&self, anchor: Option<Anchor>) {
        let Some(anchor) = anchor else {
            return;
        };
        let viewport = {
            let handle = self.scroll.0.borrow();
            handle.base_handle.bounds().size.height.as_f32()
        };
        if viewport <= 0.0 || self.rows.is_empty() {
            return;
        }
        let by_index = |index: u32| self.rows.iter().position(|row| row.item_index() == Some(index));
        let row_ix = anchor
            .ordinal
            .and_then(|ordinal| {
                self.rows
                    .iter()
                    .position(|row| matches!(row, Row::Item { item, .. } if item.ordinal == ordinal))
            })
            .or_else(|| by_index(anchor.index))
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| row.item_index().is_some_and(|index| index >= anchor.index))
            })
            .or_else(|| self.rows.iter().rposition(|row| row.item_index().is_some()));
        let Some(row_ix) = row_ix else {
            return;
        };
        let total_height = self.rows.len() as f32 * ROW_HEIGHT;
        let max_offset = (total_height - viewport).max(0.0);
        let wanted = (row_ix as f32 * ROW_HEIGHT - anchor.y).clamp(0.0, max_offset);
        let handle = self.scroll.0.borrow().base_handle.clone();
        handle.set_offset(point(px(0.0), px(-wanted)));
    }
}
