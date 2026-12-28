//! What dragging, selecting and the keyboard do to the rows of a playlist.

use std::rc::Rc;

use au_contracts::engine::{Intent, PlayTarget, PlaylistIntent, QueueIntent, Spot, Start};
use au_ui_kit::track_list::DragTracks;
use gpui_kit::{Context, Modifiers, Window};

use super::detail::PlaylistView;
use super::drag::PlaylistDrag;
use super::logic::{Placed, plan_moves};

impl PlaylistView {
    pub(super) fn row_spots(&self, spot: Spot) -> Rc<[Spot]> {
        if self.selected.contains(&spot.index) {
            self.selected_spots()
        } else {
            Rc::from([spot])
        }
    }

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

    pub(super) fn drop_tracks(&mut self, drag: &DragTracks, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.id;
        drag.with_target(&self.ui, window, cx, move |what, ui, _, _| {
            ui.engine.dispatch(Intent::Playlist(PlaylistIntent::Add { id, what }));
        });
    }

    pub(super) fn play_song(&self, row: usize) {
        let what = if self.sort.is_some() {
            let Some(ids) = self
                .sorted
                .iter()
                .map(|&spot| self.item_at_index(spot).map(|item| item.track.id))
                .collect::<Option<Vec<_>>>()
            else {
                return;
            };
            PlayTarget::Tracks(ids)
        } else {
            PlayTarget::Playlist(self.id)
        };
        // A playlist may contain the same song more than once.
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what,
            start: Start::Place { index: row as u32 },
            shuffle: None,
        }));
    }

    pub(super) fn click_select(&mut self, spot: u32, mods: Modifiers, cx: &mut Context<Self>) {
        let shift = mods.shift;
        let secondary = mods.secondary(cx);
        self.selection.take();
        if shift && let Some(anchor) = self.anchor {
            if !secondary {
                self.selected.clear();
            }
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

    pub(super) fn move_spots(&mut self, spots: &[Spot], up: bool, cx: &mut Context<Self>) {
        if self.sort.is_some() {
            return;
        }
        let total = self.total.unwrap_or(0) as usize;
        let (Some(first), Some(last)) = (spots.first(), spots.last()) else {
            return;
        };
        if up && first.index == 0 {
            return;
        }
        let gap = if up {
            first.index as usize - 1
        } else {
            (last.index as usize + 2).min(total)
        };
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
