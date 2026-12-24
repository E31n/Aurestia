//! Loading a folder, moving through its history and playing from it.

use au_contracts::engine::{
    FolderPage, Intent, PlayTarget, Query, QueryResult, QueueIntent, Start, TrackPage,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_ui_kit::t;
use gpui_kit::{Context, ScrollStrategy, UniformListScrollHandle};

use super::FolderView;
use super::rows::artists_line;

impl FolderView {
    pub(super) fn load(&mut self, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        let generation = self.generation;
        self.loading = true;
        self.error = None;
        self.folders.clear();
        self.tracks.clear();
        self.track_total = None;
        self.selected_track = None;
        self.folder_scroll = UniformListScrollHandle::new();
        self.tracks_scroll = UniformListScrollHandle::new();
        let Some(source) = self.source else {
            self.loading = false;
            return;
        };
        let path = self.path.clone();
        let ui = self.ui.clone();
        cx.spawn(async move |view, cx| {
            let mut offset = 0u32;
            loop {
                let answer = ui
                    .engine
                    .query(Query::Folder {
                        source,
                        path: path.clone(),
                        offset,
                        limit: super::FOLDER_PAGE,
                    })
                    .await;
                let stop = view
                    .update(cx, |view, cx| {
                        if view.generation != generation {
                            return true;
                        }
                        match answer {
                            Ok(QueryResult::Folder(page)) => {
                                let FolderPage { folders, tracks, .. } = page;
                                if offset == 0 {
                                    view.folders = folders;
                                }
                                let TrackPage {
                                    items,
                                    total,
                                    offset: page_offset,
                                } = tracks;
                                let received = items.len() as u32;
                                view.tracks.extend(items);
                                view.track_total = Some(total);
                                view.error = None;
                                view.loading = false;
                                let next = page_offset.saturating_add(received);
                                offset = next;
                                let done = next >= total || received == 0;
                                cx.notify();
                                done
                            }
                            Ok(_) => {
                                view.error = Some(CoreError::new(
                                    ErrorCode::Internal,
                                    "expected a folder page",
                                ));
                                view.loading = false;
                                cx.notify();
                                true
                            }
                            Err(error) => {
                                view.error = Some(error);
                                view.loading = false;
                                cx.notify();
                                true
                            }
                        }
                    })
                    .unwrap_or(true);
                if stop {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn navigate(&mut self, path: String, cx: &mut Context<Self>) {
        let path = path.trim_matches('/').to_owned();
        if path == self.path {
            return;
        }
        self.history.truncate(self.at + 1);
        self.history.push(path.clone());
        self.at = self.history.len() - 1;
        self.path = path;
        self.load(cx);
    }

    pub(super) fn go_back(&mut self, cx: &mut Context<Self>) {
        if self.at == 0 {
            return;
        }
        self.at -= 1;
        self.path = self.history[self.at].clone();
        self.load(cx);
    }

    pub(super) fn go_forward(&mut self, cx: &mut Context<Self>) {
        if self.at + 1 >= self.history.len() {
            return;
        }
        self.at += 1;
        self.path = self.history[self.at].clone();
        self.load(cx);
    }

    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        self.load(cx);
    }

    pub(super) fn play_current(&self) {
        let Some(source) = self.source else {
            return;
        };
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source,
                path: self.path.clone(),
            },
            start: Start::First,
            shuffle: None,
        }));
    }

    pub(super) fn play_track(&self, id: TrackId) {
        let Some(source) = self.source else {
            return;
        };
        self.ui.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Folder {
                source,
                path: self.path.clone(),
            },
            start: Start::Song { id },
            shuffle: None,
        }));
    }

    pub(super) fn click_track(&mut self, id: TrackId, double: bool, cx: &mut Context<Self>) {
        self.selected_track = Some(id);
        if double {
            self.play_track(id);
        }
        cx.notify();
    }

    pub(super) fn move_track_selection(&mut self, forward: bool, cx: &mut Context<Self>) -> bool {
        if self.tracks.is_empty() {
            return false;
        }
        let current = self
            .selected_track
            .and_then(|id| self.tracks.iter().position(|track| track.id == id));
        let next = match (current, forward) {
            (Some(index), true) => (index + 1).min(self.tracks.len() - 1),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => self.tracks.len() - 1,
        };
        let id = self.tracks[next].id;
        self.selected_track = Some(id);
        self.tracks_scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
        true
    }

    pub(super) fn activate_track_selection(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(id) = self.selected_track else {
            return false;
        };
        if !self.tracks.iter().any(|track| track.id == id) {
            return false;
        }
        self.play_track(id);
        cx.notify();
        true
    }

    pub(super) fn folder_row_label(name: &str, tracks: u32) -> String {
        let songs = t!("find.folder-songs", count = tracks);
        format!("{name} — {songs}")
    }

    pub(super) fn track_row_label(title: &str, artists: &[au_contracts::model::ArtistRef]) -> String {
        let artists = artists_line(artists);
        if artists.is_empty() {
            title.to_owned()
        } else {
            format!("{title} — {artists}")
        }
    }
}
