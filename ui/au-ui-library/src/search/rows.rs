//! Turning the answers into display rows: headers, notes, placeholders and the selectable results.

use std::rc::Rc;

use au_ui_kit::t;
use gpui_kit::SharedString;

use super::error_text;
use super::filter::Filter;
use super::model::{ItemKey, ItemKind, LiveSection, Row, SearchItem, hits_empty};

/// So many results of each part are there under "All". The rest is one step away.
const SECTION_ROWS: usize = 5;
const SKELETON_ROWS: usize = 3;

struct Rows {
    filter: Filter,
    rows: Vec<Row>,
    selectable: Vec<ItemKey>,
}

impl Rows {
    fn note(&mut self, text: SharedString, error: bool) {
        self.rows.push(Row::Note { text, error });
    }

    /// `label` is for a screen reader, which is told once.
    fn skeletons(&mut self, label: SharedString) {
        self.rows.push(Row::Skeleton(Some(label)));
        self.rows.extend((1..SKELETON_ROWS).map(|_| Row::Skeleton(None)));
    }

    fn section(&mut self, part: Filter, title: SharedString, items: impl ExactSizeIterator<Item = SearchItem>) {
        let count = items.len();
        if count == 0 || !self.filter.shows(part) {
            return;
        }
        self.rows.push(Row::Header(heading(title, count)));
        let shown = if self.filter == Filter::All {
            SECTION_ROWS
        } else {
            count
        };
        for item in items.take(shown) {
            self.selectable.push(item.key.clone());
            self.rows.push(Row::Item(item));
        }
        if count > shown {
            let key = ItemKey::ShowAll(part);
            self.selectable.push(key.clone());
            self.rows.push(Row::ShowAll { key, count });
        }
    }
}

impl super::SearchView {
    pub(super) fn rebuild_rows(&mut self) {
        let mut rows = Rows {
            filter: self.filter,
            rows: Vec::new(),
            selectable: Vec::new(),
        };
        if self.nothing_found() {
            self.error_rows(&mut rows);
        } else if !self.text.trim().is_empty() {
            self.library_rows(&mut rows);
            for section in &self.live {
                self.live_rows(section, &mut rows);
            }
        }
        self.rows = Rc::new(rows.rows);
        self.selectable = rows.selectable;
        self.clamp_selection();
    }

    pub(super) fn library_loading(&self) -> bool {
        self.library.loading
    }

    /// Whether this source is being asked and shows nothing from before.
    pub(super) fn section_loading(&self, section: &LiveSection) -> bool {
        section.loading && section.hits.as_ref().is_none_or(|answer| answer.hits.is_empty())
    }

    /// Everybody has answered, and nobody has anything. When all of them failed, that says nothing about the music.
    pub(super) fn nothing_found(&self) -> bool {
        if self.library_loading() || self.live.iter().any(|section| section.loading) {
            return false;
        }
        let library = self.library.hits.as_ref().map(|answer| hits_empty(&answer.hits));
        let live = self
            .live
            .iter()
            .map(|section| section.hits.as_ref().map(|answer| answer.hits.is_empty()));
        let empty: Vec<bool> = live.chain([library]).flatten().collect();
        !empty.is_empty() && !empty.contains(&false)
    }

    /// Only what went wrong, each with the name of its source, because there are no headers.
    fn error_rows(&self, rows: &mut Rows) {
        if let Some(error) = &self.library.error {
            rows.note(error_text(error), true);
        }
        for section in &self.live {
            if let Some(error) = &section.error {
                let error = error_text(error).to_string();
                rows.note(
                    t!("find.source-error", source = section.name.clone(), error = error),
                    true,
                );
            }
        }
    }

    fn library_rows(&self, rows: &mut Rows) {
        if matches!(self.filter, Filter::Source(_)) {
            return;
        }
        if let Some(error) = &self.library.error {
            rows.note(error_text(error), true);
            return;
        }
        let before = rows.rows.len();
        if let Some(answer) = &self.library.hits {
            let query: SharedString = answer.text.clone().into();
            let item = |key: ItemKey, kind: ItemKind| SearchItem {
                key,
                query: query.clone(),
                kind,
            };
            let hits = &answer.hits;
            rows.section(
                Filter::Songs,
                t!("find.songs-section"),
                hits.tracks
                    .iter()
                    .map(|track| item(ItemKey::Track(track.id), ItemKind::Track(Box::new(track.clone())))),
            );
            rows.section(
                Filter::Albums,
                t!("find.albums-section"),
                hits.albums
                    .iter()
                    .map(|album| item(ItemKey::Album(album.id), ItemKind::Album(Box::new(album.clone())))),
            );
            rows.section(
                Filter::Artists,
                t!("find.artists-section"),
                hits.artists
                    .iter()
                    .map(|artist| item(ItemKey::Artist(artist.id), ItemKind::Artist(Box::new(artist.clone())))),
            );
            rows.section(
                Filter::Playlists,
                t!("find.playlists-section"),
                hits.playlists.iter().map(|playlist| {
                    item(
                        ItemKey::Playlist(playlist.id),
                        ItemKind::Playlist(Box::new(playlist.clone())),
                    )
                }),
            );
            rows.section(
                Filter::Lyrics,
                t!("find.lyrics-section"),
                hits.lyrics.iter().enumerate().map(|(index, hit)| {
                    let track = hit.track.id;
                    item(ItemKey::Lyric { track, index }, ItemKind::Lyric(Box::new(hit.clone())))
                }),
            );
        }
        if rows.rows.len() > before {
            return;
        }
        if self.library_loading() {
            rows.skeletons(t!("find.searching-library"));
        } else if self.filter == Filter::All {
            rows.note(t!("find.library-no-matches"), false);
        } else {
            rows.note(t!("find.filter-no-matches"), false);
        }
    }

    fn live_rows(&self, section: &LiveSection, rows: &mut Rows) {
        let source = section.source;
        let part = Filter::Source(source);
        if !self.filter.shows(part) {
            return;
        }
        let name: SharedString = section.name.clone().into();
        if let Some(error) = &section.error {
            rows.rows.push(Row::Header(name));
            rows.note(error_text(error), true);
        } else if let Some(answer) = section.hits.as_ref().filter(|answer| !answer.hits.is_empty()) {
            let query: SharedString = answer.text.clone().into();
            let items = answer.hits.iter().enumerate().map(|(index, hit)| SearchItem {
                key: ItemKey::Live { source, index },
                query: query.clone(),
                kind: ItemKind::Live {
                    source,
                    hit: Box::new(hit.clone()),
                },
            });
            if self.filter == part && answer.hits.iter().any(|hit| hit.video) {
                let (videos, songs): (Vec<_>, Vec<_>) =
                    items.partition(|item| matches!(&item.kind, ItemKind::Live { hit, .. } if hit.video));
                rows.section(part, name, songs.into_iter());
                rows.section(part, t!("find.videos"), videos.into_iter());
            } else {
                rows.section(part, name, items);
            }
        } else {
            rows.rows.push(Row::Header(name));
            if self.section_loading(section) {
                rows.skeletons(t!("find.searching-source", source = section.name.clone()));
            } else {
                rows.note(t!("find.source-no-matches", source = section.name.clone()), false);
            }
        }
    }

    fn clamp_selection(&mut self) {
        if let Some(selected) = &self.selected
            && !self.selectable.contains(selected)
        {
            self.selected = None;
        }
    }
}

fn heading(label: SharedString, count: usize) -> SharedString {
    format!("{label} ({count})").into()
}
