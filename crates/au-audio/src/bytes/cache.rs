//! An engine owns one window of original recordings. A preload can finish before
//! the current song, so neither completion time nor recency determines membership.
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::audio::PlayToken;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::VersionId;
use au_contracts::provider::StreamSource;

use super::Opened;
use super::storage::memory::Memory;
use crate::decode::ByteSource;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheSlot {
    pub token: PlayToken,
    pub version: VersionId,
    pub original: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheWindow {
    pub current: CacheSlot,
    pub next: Option<CacheSlot>,
    /// During startup the next file may still be among the restored disk entries.
    pub resolving: bool,
}

#[derive(Default)]
pub struct SongCache(Mutex<State>);

#[derive(Default)]
struct State {
    enabled: bool,
    limit: u64,
    previous: Option<VersionId>,
    resolving: bool,
    current: Option<CacheSlot>,
    next: Option<CacheSlot>,
    songs: Vec<Song>,
}

#[derive(Clone)]
struct Song {
    version: VersionId,
    len: u64,
    data: Memory,
}

impl State {
    fn trim(&mut self) {
        let mut remaining = self.limit;
        // The current song takes priority, then the preload and finally the previous song.
        let current = self.current.map(|slot| slot.version);
        let next = self.next.map(|slot| slot.version);
        self.songs.sort_by_key(|song| {
            if Some(song.version) == current {
                0
            } else if Some(song.version) == next {
                1
            } else {
                2
            }
        });
        self.songs.retain(|song| {
            if self.enabled && song.len <= remaining && [current, next, self.previous].contains(&Some(song.version)) {
                remaining -= song.len;
                true
            } else {
                false
            }
        });
    }
}

impl SongCache {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn configure(&self, enabled: bool, limit: u64) {
        let mut state = self.lock();
        state.enabled = enabled;
        state.limit = limit;
        state.trim();
    }

    pub fn in_memory(&self) -> bool {
        self.lock().enabled
    }

    pub fn follow(&self, window: CacheWindow) {
        let CacheWindow {
            current,
            next,
            resolving,
        } = window;
        let mut state = self.lock();
        if let Some(old) = state.current
            && old.version != current.version
        {
            state.previous = Some(old.version);
        }
        state.current = Some(current);
        state.next = next;
        state.resolving = resolving;
        state.trim();
    }

    /// None before the first load preserves the last disk window across a restart.
    pub fn disk_window(&self) -> Option<[Option<VersionId>; 3]> {
        let state = self.lock();
        if state.enabled {
            return Some([None; 3]);
        }
        if state.previous.is_none() && state.resolving {
            return None;
        }
        Some([
            state.previous,
            Some(state.current?.version),
            state.next.map(|slot| slot.version),
        ])
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn limit(&self) -> u64 {
        self.lock().limit
    }

    pub fn bytes(&self) -> u64 {
        self.lock().songs.iter().map(|song| song.len).sum()
    }

    pub fn clear(&self) -> bool {
        let mut state = self.lock();
        let current = state.current.map(|slot| slot.version);
        let before = state.songs.len();
        state.songs.retain(|song| Some(song.version) == current);
        before != state.songs.len()
    }

    pub fn source(&self, version: VersionId) -> Option<StreamSource> {
        self.lock()
            .songs
            .iter()
            .any(|song| song.version == version)
            .then(|| StreamSource::Blob {
                key: format!("playback:{}", version.0),
            })
    }

    pub fn open(&self, key: &str) -> Result<Opened, CoreError> {
        let version = key
            .strip_prefix("playback:")
            .and_then(|s| s.parse().ok())
            .map(VersionId);
        let song = self
            .lock()
            .songs
            .iter()
            .find(|song| Some(song.version) == version)
            .cloned()
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "the song has left the playback cache"))?;
        Ok(Opened {
            bytes: Box::new(Replay { song, at: 0 }),
            arrived: None,
        })
    }

    #[cfg(any(not(target_family = "wasm"), test))]
    pub(super) fn finish(&self, token: PlayToken, data: Memory, len: u64) {
        let mut state = self.lock();
        let Some(slot) = [state.current, state.next]
            .into_iter()
            .flatten()
            .find(|slot| slot.token == token && slot.original)
        else {
            return;
        };
        if !state.enabled || len == 0 || len > state.limit {
            return;
        }
        state.songs.retain(|song| song.version != slot.version);
        state.songs.push(Song {
            version: slot.version,
            len,
            data,
        });
        state.trim();
    }
}

struct Replay {
    song: Song,
    at: u64,
}

impl ByteSource for Replay {
    fn len(&self) -> Option<u64> {
        Some(self.song.len)
    }
    fn is_live(&self) -> bool {
        false
    }
}

impl Seek for Replay {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self.song.len.checked_add_signed(by),
        }
        .ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl Read for Replay {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let n = self.song.len.saturating_sub(self.at).min(out.len() as u64) as usize;
        if n == 0 {
            return Ok(0);
        }
        let read = self.song.data.read(self.at, &mut out[..n])?;
        self.at += read as u64;
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(id: i64) -> CacheSlot {
        CacheSlot {
            token: PlayToken(id as u64),
            version: VersionId(id),
            original: true,
        }
    }

    #[test]
    fn follow_preload_changes_ignore_old_tokens_and_transcodes() {
        let cache = SongCache::default();
        assert!(!cache.in_memory());
        cache.configure(true, 30);
        let finish = |id| cache.finish(slot(id).token, Memory::default(), 10);
        let follow = |current, next| {
            cache.follow(CacheWindow {
                current: slot(current),
                next: Some(next),
                resolving: false,
            })
        };
        follow(1, slot(2));
        finish(2);
        finish(1);
        follow(2, slot(3));
        finish(3);
        assert_eq!(cache.bytes(), 30);
        follow(2, slot(4));
        finish(3);
        assert!(cache.source(VersionId(3)).is_none());
        finish(4);
        assert_eq!(cache.bytes(), 30);
        follow(
            4,
            CacheSlot {
                original: false,
                ..slot(5)
            },
        );
        finish(5);
        assert!(cache.source(VersionId(1)).is_none());
        assert!(cache.source(VersionId(5)).is_none());
        assert!(cache.source(VersionId(2)).is_some());
        assert!(cache.clear());
        assert_eq!(cache.bytes(), 10);
        assert!(cache.source(VersionId(4)).is_some());
        cache.configure(true, 9);
        assert_eq!(cache.bytes(), 0);
    }
}
