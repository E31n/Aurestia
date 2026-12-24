//! What the library says about the songs on the screen. A queue only knows their ids.

use std::collections::{BTreeMap, BTreeSet};
use std::future::poll_fn;
use std::task::Poll;

use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::model::Track;
use au_contracts::rt::BoxFut;

use crate::spine::EngineCx;

/// More than this is only kept while it is on the screen.
const MOST_KEPT: usize = 500;

/// Keeps them, so that a title is not read again whenever the next song begins.
#[derive(Default)]
pub struct Songs {
    known: BTreeMap<TrackId, Known>,
    /// Goes up when the library has changed. What was read in an earlier round has to be read again.
    round: u64,
    version: u64,
    reading: bool,
}

struct Known {
    /// `None`: the library does not have this song.
    song: Option<Track>,
    round: u64,
}

impl Songs {
    /// Goes up when something here has changed.
    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn get(&self, id: TrackId) -> Option<&Track> {
        self.known.get(&id).and_then(|known| known.song.as_ref())
    }

    /// Also when all that is known is that the library does not have it.
    pub fn is_known(&self, id: TrackId) -> bool {
        self.known.contains_key(&id)
    }

    pub fn put(&mut self, song: Track) {
        self.keep(song.id, Some(song), self.round);
    }

    /// The library does not have it. When it had it before, that is still the best there is to show.
    pub fn put_missing(&mut self, id: TrackId) {
        self.keep(id, None, self.round);
    }

    /// The library has changed: likes, titles, everything may be different.
    pub fn outdated(&mut self) {
        self.round += 1;
    }

    /// Which of these have to be read now, and in which round. `None`: none, or somebody is reading already and comes
    /// back soon.
    pub fn begin_reading(&mut self, wanted: &BTreeSet<TrackId>) -> Option<(u64, BTreeSet<TrackId>)> {
        if self.reading {
            return None;
        }
        if self.known.len() > MOST_KEPT {
            self.known.retain(|id, _| wanted.contains(id));
        }
        let fresh = |id: &TrackId| self.known.get(id).is_some_and(|known| known.round == self.round);
        let missing: BTreeSet<TrackId> = wanted.iter().copied().filter(|id| !fresh(id)).collect();
        self.reading = !missing.is_empty();
        self.reading.then_some((self.round, missing))
    }

    /// The answer to `begin_reading`.
    pub fn have_read(&mut self, round: u64, songs: Vec<(TrackId, Option<Track>)>) {
        self.reading = false;
        for (id, song) in songs {
            self.keep(id, song, round);
        }
    }

    fn keep(&mut self, id: TrackId, song: Option<Track>, round: u64) {
        let old = self.known.remove(&id);
        let was_known = old.is_some();
        let old = old.and_then(|known| known.song);
        if !was_known || (song.is_some() && song != old) {
            self.version += 1;
        }
        let song = song.or(old);
        self.known.insert(id, Known { song, round });
    }
}

/// Asks for all of them at once: the database answers several questions at the same time.
pub async fn read(cx: &EngineCx, ids: BTreeSet<TrackId>) -> Vec<(TrackId, Option<Track>)> {
    type Answer<'a> = BoxFut<'a, Result<Track, CoreError>>;
    let library = cx.library();
    let mut asked: Vec<(TrackId, Answer<'_>)> = ids.into_iter().map(|id| (id, library.track(id))).collect();
    let mut songs = Vec::with_capacity(asked.len());
    poll_fn(|task| {
        asked.retain_mut(|(id, answer)| match answer.as_mut().poll(task) {
            Poll::Ready(song) => {
                if let Err(error) = &song {
                    tracing::debug!(track = id.0, code = ?error.code, "the library cannot tell about a song");
                }
                songs.push((*id, song.ok()));
                false
            }
            Poll::Pending => true,
        });
        if asked.is_empty() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    songs
}
