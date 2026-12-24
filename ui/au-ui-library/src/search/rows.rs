//! Turning the answers into display rows: headers, notes and the selectable results.

use std::rc::Rc;

use au_ui_kit::t;
use gpui_kit::SharedString;

use super::error_text;
use super::model::{ItemKey, ItemKind, Row, SearchItem, hits_empty};

impl super::SearchView {
    pub(super) fn rebuild_rows(&mut self) {
        if self.requested.is_empty() {
            self.rows = Rc::new(Vec::new());
            self.selectable.clear();
            self.selected = None;
            return;
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut selectable: Vec<ItemKey> = Vec::new();

        if self.library.loading && self.library.hits.is_none() && self.library.error.is_none() {
            rows.push(Row::Note {
                text: t!("find.searching-library"),
                error: false,
            });
        }
        if let Some(error) = &self.library.error {
            rows.push(Row::Note {
                text: error_text(error),
                error: true,
            });
        }
        if let Some(answer) = &self.library.hits {
            let query: SharedString = answer.text.clone().into();
            let hits = &answer.hits;
            if !hits.tracks.is_empty() {
                rows.push(Row::Header(heading(
                    t!("find.songs-section"),
                    hits.tracks.len(),
                )));
                for track in &hits.tracks {
                    let id = track.id;
                    let key = ItemKey::Track(id);
                    selectable.push(key.clone());
                    rows.push(Row::Item(SearchItem {
                        key,
                        query: query.clone(),
                        kind: ItemKind::Track(Box::new(track.clone())),
                    }));
                }
            }
            if !hits.albums.is_empty() {
                rows.push(Row::Header(heading(
                    t!("find.albums-section"),
                    hits.albums.len(),
                )));
                for album in &hits.albums {
                    let id = album.id;
                    let key = ItemKey::Album(id);
                    selectable.push(key.clone());
                    rows.push(Row::Item(SearchItem {
                        key,
                        query: query.clone(),
                        kind: ItemKind::Album(Box::new(album.clone())),
                    }));
                }
            }
            if !hits.artists.is_empty() {
                rows.push(Row::Header(heading(
                    t!("find.artists-section"),
                    hits.artists.len(),
                )));
                for artist in &hits.artists {
                    let id = artist.id;
                    let key = ItemKey::Artist(id);
                    selectable.push(key.clone());
                    rows.push(Row::Item(SearchItem {
                        key,
                        query: query.clone(),
                        kind: ItemKind::Artist(Box::new(artist.clone())),
                    }));
                }
            }
            if !hits.playlists.is_empty() {
                rows.push(Row::Header(heading(
                    t!("find.playlists-section"),
                    hits.playlists.len(),
                )));
                for playlist in &hits.playlists {
                    let id = playlist.id;
                    let key = ItemKey::Playlist(id);
                    selectable.push(key.clone());
                    rows.push(Row::Item(SearchItem {
                        key,
                        query: query.clone(),
                        kind: ItemKind::Playlist(Box::new(playlist.clone())),
                    }));
                }
            }
            if !hits.lyrics.is_empty() {
                rows.push(Row::Header(heading(
                    t!("find.lyrics-section"),
                    hits.lyrics.len(),
                )));
                for (index, hit) in hits.lyrics.iter().enumerate() {
                    let key = ItemKey::Lyric {
                        track: hit.track.id,
                        index,
                    };
                    selectable.push(key.clone());
                    rows.push(Row::Item(SearchItem {
                        key,
                        query: query.clone(),
                        kind: ItemKind::Lyric(Box::new(hit.clone())),
                    }));
                }
            }
            if hits_empty(hits) && !self.library.loading && self.library.error.is_none() {
                rows.push(Row::Note {
                    text: t!("find.library-no-matches"),
                    error: false,
                });
            }
        }

        for section in &self.live {
            rows.push(Row::Header(SharedString::from(section.name.clone())));
            if let Some(error) = &section.error {
                rows.push(Row::Note {
                    text: error_text(error),
                    error: true,
                });
                continue;
            }
            if let Some(answer) = &section.hits {
                let query: SharedString = answer.text.clone().into();
                if answer.hits.is_empty() {
                    rows.push(Row::Note {
                        text: t!("find.source-no-matches", source = section.name.clone()),
                        error: false,
                    });
                }
                for (index, hit) in answer.hits.iter().enumerate() {
                    let key = ItemKey::Live {
                        source: section.source,
                        index,
                    };
                    selectable.push(key.clone());
                    rows.push(Row::Item(SearchItem {
                        key,
                        query: query.clone(),
                        kind: ItemKind::Live {
                            source: section.source,
                            hit: Box::new(hit.clone()),
                        },
                    }));
                }
            } else if section.loading {
                rows.push(Row::Note {
                    text: t!("find.searching-source", source = section.name.clone()),
                    error: false,
                });
            }
        }

        self.rows = Rc::new(rows);
        self.selectable = selectable;
        self.clamp_selection();
    }

    pub(super) fn clamp_selection(&mut self) {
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
