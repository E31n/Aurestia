//! A compact index of both groupings, built only when a grouped view is opened.

use std::collections::{HashMap, HashSet};

use au_contracts::engine::{Query, QueryResult, QueueItem, QueuePage};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{AlbumId, ArtistId, CoverId};
use au_contracts::model::Track;
use au_contracts::nav::{Route, RouteKind};
use au_ui_kit::t;
use gpui_kit::{Context, Task, UniformListScrollHandle};

use super::QueueView;
use super::pager::PAGE_SIZE;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tab {
    #[default]
    Tracks,
    Albums,
    Artists,
}

#[derive(Hash, PartialEq, Eq)]
enum Key {
    Album(Option<AlbumId>),
    Artist(ArtistId),
    Credit(String),
}

impl Key {
    fn route(&self) -> Option<Route> {
        let (kind, id) = match self {
            Self::Album(Some(id)) => (RouteKind::Album, id.0),
            Self::Artist(id) => (RouteKind::Artist, id.0),
            _ => return None,
        };
        Some(Route {
            kind,
            id: Some(id),
            text: None,
        })
    }
}

pub(super) struct Group {
    pub title: String,
    pub cover: Option<CoverId>,
    pub route: Option<Route>,
    pub first_ordinal: u32,
    // Positions are in queue order. Ordinals may be sparse or out of order after a move.
    pub positions: Vec<u32>,
}

#[derive(Default)]
pub(super) struct Groups {
    // A library revision (including play counts) does not change queue positions.
    // Keep the visible list stable while its replacement is assembled.
    previous: Option<[Vec<Group>; 2]>,
    albums: Vec<Group>,
    artists: Vec<Group>,
    lookup: HashMap<Key, usize>,
    revision: Option<u64>,
    offset: u32,
    task: Option<Task<()>>,
    pub failed: bool,
    pub selected: Option<usize>,
    pub scroll: UniformListScrollHandle,
}

impl Groups {
    pub(super) fn loading(&self) -> bool {
        self.task.is_some()
    }

    fn add(&mut self, key: Key, title: &str, item: &QueueItem, position: u32, cover: Option<CoverId>) {
        let album = matches!(key, Key::Album(_));
        let list = if album { &mut self.albums } else { &mut self.artists };
        let index = *self.lookup.entry(key).or_insert_with_key(|key| {
            let index = list.len();
            let title = if !title.trim().is_empty() {
                title.trim().to_owned()
            } else if album {
                t!("queue.unknown-album").to_string()
            } else {
                t!("queue.unknown-artist").to_string()
            };
            list.push(Group {
                title,
                cover,
                route: key.route(),
                first_ordinal: item.ordinal,
                positions: Vec::new(),
            });
            index
        });
        let group = &mut list[index];
        group.cover = group.cover.or(cover);
        // A credit may be repeated within one recording. A later queue occurrence still counts.
        if group.positions.last() != Some(&position) {
            group.positions.push(position);
        }
    }

    fn append(&mut self, page: QueuePage, tracks: Vec<Track>) {
        self.revision = Some(page.revision);
        let metadata: HashMap<_, _> = tracks.into_iter().map(|track| (track.id, track)).collect();
        for item in page.items {
            let track = metadata.get(&item.track);
            let cover = item.cover.or_else(|| track.and_then(|t| t.cover));
            let album = track.and_then(|t| t.album.as_ref());
            self.add(
                Key::Album(album.map(|a| a.id)),
                album.map_or("", |a| &a.title),
                &item,
                self.offset,
                cover,
            );
            let artists = track.map_or(&[][..], |t| t.artists.as_slice());
            if artists.is_empty() {
                let credit = item.artist.trim();
                self.add(Key::Credit(credit.to_lowercase()), credit, &item, self.offset, cover);
            } else {
                for artist in artists {
                    self.add(Key::Artist(artist.id), &artist.name, &item, self.offset, cover);
                }
            }
            self.offset += 1;
        }
        if self.offset == page.total {
            self.lookup = HashMap::new();
        }
    }
}

impl QueueView {
    pub(super) fn refresh_groups(&mut self) {
        let old = std::mem::take(&mut self.groups);
        if self.tab != Tab::Tracks && !old.failed {
            self.groups.previous = old.previous.or(Some([old.albums, old.artists]));
            self.groups.scroll = old.scroll;
            self.groups.selected = old.selected;
        }
    }

    pub(super) fn group_rows(&self) -> &[Group] {
        if let Some([albums, artists]) = &self.groups.previous {
            return match self.tab {
                Tab::Tracks => &[],
                Tab::Albums => albums,
                Tab::Artists => artists,
            };
        }
        match self.tab {
            Tab::Tracks => &[],
            Tab::Albums => &self.groups.albums,
            Tab::Artists => &self.groups.artists,
        }
    }

    pub(super) fn pause_groups(&mut self) {
        self.groups.task = None;
    }

    /// Read at most one page at a time, outside the track list's five-page viewport cache.
    /// Resetting the index drops its task, including on a switch to a different queue.
    pub(super) fn load_groups(&mut self, cx: &mut Context<Self>) {
        let total = self.total();
        let offset = self.groups.offset;
        if self.tab == Tab::Tracks || self.groups.loading() || self.groups.failed || offset >= total {
            return;
        }
        let queue = self.query_queue();
        let revision = if queue.is_none() {
            Some(self.slice.revision)
        } else {
            self.groups.revision
        };
        let cached = self.pager.cached_page(offset);
        let engine = self.ui.engine.clone();
        self.groups.task = Some(cx.spawn(async move |view, cx| {
            let page = match cached {
                Some(page) => Some(page),
                None => match engine
                    .query(Query::Queue {
                        queue,
                        offset,
                        limit: PAGE_SIZE,
                    })
                    .await
                {
                    Ok(QueryResult::Queue(page)) => Some(page),
                    _ => None,
                },
            };
            let page = page.filter(|page| {
                page.offset == offset
                    && page.total == total
                    && revision.is_none_or(|r| page.revision == r)
                    && !page.items.is_empty()
                    && page.items.len() <= PAGE_SIZE.min(total - offset) as usize
            });
            let mut page = page;
            let mut tracks = Vec::new();
            if let Some(items) = &page {
                let mut seen = HashSet::new();
                let ids: Vec<_> = items
                    .items
                    .iter()
                    .map(|item| item.track)
                    .filter(|id| seen.insert(*id))
                    .collect();
                // TracksByIds is all-or-nothing. Split only a missing batch so that
                // removing one song cannot erase the rest of the page's metadata.
                let mut pending = vec![ids.as_slice()];
                while let Some(batch) = pending.pop() {
                    match engine.query(Query::TracksByIds { ids: batch.to_vec() }).await {
                        Ok(QueryResult::Tracks(result)) => tracks.extend(result.items),
                        Err(error) if error.code == ErrorCode::NotFound => {
                            if batch.len() > 1 {
                                let (left, right) = batch.split_at(batch.len() / 2);
                                pending.extend([right, left]);
                            }
                        }
                        _ => {
                            page = None;
                            break;
                        }
                    }
                }
            }
            let _ = view.update(cx, move |view, cx| {
                view.pause_groups();
                if let Some(page) = page {
                    view.groups.append(page, tracks);
                    if view.groups.offset == total && view.groups.previous.is_some() {
                        let ordinal = view
                            .groups
                            .selected
                            .and_then(|i| view.group_rows().get(i))
                            .map(|g| g.first_ordinal);
                        view.groups.previous = None;
                        if let Some(ordinal) = ordinal {
                            let rows = view.group_rows();
                            let index = view
                                .groups
                                .selected
                                .filter(|&i| rows.get(i).is_some_and(|g| g.first_ordinal == ordinal));
                            view.groups.selected =
                                index.or_else(|| rows.iter().position(|g| g.first_ordinal == ordinal));
                        }
                    }
                    view.load_groups(cx);
                } else {
                    view.groups.failed = true;
                }
                cx.notify();
            });
        }));
    }
}
