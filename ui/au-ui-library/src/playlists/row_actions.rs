//! What dragging, selecting and the keyboard do to the rows of a playlist.

use std::rc::Rc;

use au_contracts::engine::{Intent, PlayTarget, PlaylistIntent, QueueIntent, Spot, Start};
use au_contracts::ids::TrackId;
use au_ui_kit::track_list::DragTracks;
use gpui_kit::{Context, Window};

use super::detail::PlaylistView;
use super::drag::PlaylistDrag;
use super::logic::{Placed, plan_moves};

impl PlaylistView {
    /// Never remove or drag just the loaded part of a Shift selection.
    pub(super) fn selected_spots(&self) -> Rc<[Spot]> {
        Rc::clone(self.selection.get_or_init(|| {
            self.selected
                .iter()
                .map(|&index| {
                    let item = self.item_at_index(index)?;
                    Some(Spot {
                        index,
                        track: item.track.id,
                    })
                })
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default()
                .into()
        }))
    }

    pub(super) fn drop_reorder(&mut self, drag: &PlaylistDrag, gap: usize, cx: &mut Context<Self>) {
        if drag.id != self.id || self.sort.is_some() || drag.spots.is_empty() {
            return;
        }
        let total = self.total.unwrap_or(0) as usize;
        let placed: Vec<Placed> = drag
            .spots
            .iter()
            .map(|spot| Placed {
                index: spot.index,
                track: spot.track,
            })
            .collect();
        let steps = plan_moves(&placed, gap, total);
        for step in steps {
            self.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Move {
                id: self.id,
                from: step.from,
                to: step.to,
            }));
        }
        self.selected.clear();
        self.selection.take();
        self.anchor = None;
        cx.notify();
    }

    pub(super) fn drop_tracks(&mut self, drag: &DragTracks, cx: &mut Context<Self>) {
        if drag.0.is_empty() {
            return;
        }
        self.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Add {
            id: self.id,
            what: PlayTarget::Tracks(drag.0.clone()),
        }));
        cx.notify();
    }

    pub(super) fn play_song(&self, track: TrackId) {
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Playlist(self.id),
            start: Start::Song { id: track },
            shuffle: None,
        }));
    }

    pub(super) fn click_select(&mut self, spot: u32, window: &mut Window, cx: &mut Context<Self>) {
        let mods = window.modifiers();
        let shift = mods.shift;
        let secondary = mods.secondary(cx);
        self.selection.take();
        if shift && let Some(anchor) = self.anchor {
            self.selected.clear();
            if self.sort.is_some() {
                let start = self.sorted.iter().position(|&index| index == anchor);
                let end = self.sorted.iter().position(|&index| index == spot);
                if let (Some(a), Some(b)) = (start, end) {
                    self.selected.extend(&self.sorted[a.min(b)..=a.max(b)]);
                }
            } else {
                self.selected.extend(anchor.min(spot)..=anchor.max(spot));
                self.fill_pages(self.generation, cx);
            }
        } else if secondary {
            let was_selected = self.selected.remove(&spot);
            if !was_selected {
                self.selected.insert(spot);
            }
            self.anchor = Some(spot);
        } else {
            self.selected.clear();
            self.selected.insert(spot);
            self.anchor = Some(spot);
        }
        cx.notify();
    }

    pub(super) fn remove_spots(&mut self, spots: Vec<Spot>, cx: &mut Context<Self>) {
        if spots.is_empty() {
            return;
        }
        self.ui
            .engine
            .dispatch(Intent::Playlist(PlaylistIntent::Remove { id: self.id, spots }));
        self.selected.clear();
        self.selection.take();
        self.anchor = None;
        cx.notify();
    }

    pub(super) fn move_selection(&mut self, up: bool, cx: &mut Context<Self>) {
        if self.sort.is_some() || self.selected.is_empty() {
            return;
        }
        let total = self.total.unwrap_or(0) as usize;
        let Some(&first) = self.selected.iter().next() else {
            return;
        };
        let Some(&last) = self.selected.iter().next_back() else {
            return;
        };
        if up && first == 0 {
            return;
        }
        let gap = if up {
            first as usize - 1
        } else {
            (last as usize + 2).min(total)
        };
        let spots = self.selected_spots();
        if spots.is_empty() {
            return;
        }
        let placed: Vec<Placed> = spots
            .iter()
            .map(|spot| Placed {
                index: spot.index,
                track: spot.track,
            })
            .collect();
        let steps = plan_moves(&placed, gap, total);
        if steps.is_empty() {
            return;
        }
        for step in steps {
            self.ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Move {
                id: self.id,
                from: step.from,
                to: step.to,
            }));
        }
        let before = placed.iter().filter(|item| (item.index as usize) < gap).count();
        let start = gap.saturating_sub(before);
        self.selection.take();
        self.selected = (start..start + placed.len()).map(|index| index as u32).collect();
        self.anchor = Some(start as u32);
        cx.notify();
    }
}
