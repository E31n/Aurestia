//! A playlist stores recordings. A server uses its own keys, sometimes several
//! for different editions of the same recording. Only server keys go on the wire.

use std::collections::{BTreeMap, VecDeque};

use au_contracts::engine::{TrackFilter, TrackSort};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::model::{Availability, Track};
use au_store::library::LibraryRepo;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Item {
    Server(String),
    Local(TrackId),
}

pub(super) fn server(keys: &[String]) -> Vec<Item> {
    keys.iter().cloned().map(Item::Server).collect()
}

pub(super) fn keys(items: &[Item]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Server(key) => Some(key.clone()),
            Item::Local(_) => None,
        })
        .collect()
}

pub(super) fn local_only(items: &[Item]) -> Vec<TrackId> {
    items
        .iter()
        .filter_map(|item| match item {
            Item::Local(id) => Some(*id),
            Item::Server(_) => None,
        })
        .collect()
}

#[derive(Default)]
pub(super) struct Index {
    by_key: BTreeMap<String, TrackId>,
    preferred: BTreeMap<TrackId, String>,
    complete: bool,
}

impl Index {
    fn add(&mut self, source: SourceId, tracks: Vec<Track>) {
        for track in tracks {
            for version in track.versions.into_iter().filter(|v| v.source == source) {
                if version.availability != Availability::Missing {
                    self.preferred.entry(track.id).or_insert_with(|| version.item.clone());
                }
                self.by_key.insert(version.item, track.id);
            }
        }
    }

    /// A normal local edit only needs the tracks already in that playlist.
    pub(super) async fn local(lib: &LibraryRepo, source: SourceId, tracks: &[TrackId]) -> Result<Self, CoreError> {
        let mut index = Self::default();
        index.add(source, lib.tracks_by_ids(tracks.to_vec()).await?);
        Ok(index)
    }

    /// There is no item-to-track lookup in the repository yet. Share one
    /// paged pass over the source among all incoming lists.
    pub(super) async fn include(
        &mut self,
        lib: &LibraryRepo,
        source: SourceId,
        keys: &[String],
    ) -> Result<(), CoreError> {
        if self.complete || keys.iter().all(|key| self.by_key.contains_key(key)) {
            return Ok(());
        }
        self.load_all(lib, source).await
    }

    pub(super) async fn load_all(&mut self, lib: &LibraryRepo, source: SourceId) -> Result<(), CoreError> {
        let mut offset = 0;
        loop {
            let page = lib
                .tracks(TrackFilter::Source(source), TrackSort::default(), offset, 500)
                .await?;
            if page.items.is_empty() {
                break;
            }
            offset += page.items.len() as u32;
            self.add(source, page.items);
            if offset >= page.total {
                break;
            }
        }
        self.complete = true;
        Ok(())
    }

    pub(super) fn project(&self, tracks: &[TrackId], base: &[String]) -> Vec<Item> {
        // Keep each original edition in occurrence order. Choosing the best
        // version for every slot would silently rewrite unedited playlists.
        let mut editions: BTreeMap<TrackId, VecDeque<&String>> = BTreeMap::new();
        for key in base {
            if let Some(id) = self.by_key.get(key) {
                editions.entry(*id).or_default().push_back(key);
            }
        }
        tracks
            .iter()
            .map(|id| {
                let key = editions
                    .get_mut(id)
                    .and_then(VecDeque::pop_front)
                    .or_else(|| self.preferred.get(id));
                key.map_or(Item::Local(*id), |key| Item::Server(key.clone()))
            })
            .collect()
    }

    // Check the incoming list before merging. Checking only the result would
    // miss a key that vanished locally because its version was not indexed.
    pub(super) fn check_keys(&self, keys: &[String]) -> Result<(), CoreError> {
        if keys.iter().all(|key| self.by_key.contains_key(key)) {
            Ok(())
        } else {
            Err(unindexed())
        }
    }

    pub(super) fn tracks(&self, items: &[Item]) -> Result<Vec<TrackId>, CoreError> {
        items
            .iter()
            .map(|item| match item {
                Item::Local(id) => Ok(*id),
                Item::Server(key) => self.by_key.get(key).copied().ok_or_else(unindexed),
            })
            .collect()
    }
}

fn unindexed() -> CoreError {
    CoreError::new(ErrorCode::Conflict, "playlist contains an item awaiting a scan")
}
