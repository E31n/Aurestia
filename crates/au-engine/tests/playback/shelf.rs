//! Songs, servers that have them, and everything of the engine that the player asks: all of it made up.
//!
//! Songs have numbers. Song 7 is the file `7a` at the first server and `7b` at the second one.

use std::collections::BTreeMap;
use std::future::ready;
use std::sync::{Arc, Mutex};

use au_contracts::audio::MixPlan;
use au_contracts::engine::{ItemOrigin, PlayTarget, QueueEntry};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{ArtistId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::provider::{RemoteTrack, StreamSource};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_engine::handlers::playback::{self, Saved};
use au_engine::spine::{EngineCx, Event, Filled, Library, Modules, Part};
use au_testkit::{FakeProvider, FakeRuntime, library};

/// Every song is this long, unless a test changes it.
pub const LENGTH_MS: u32 = 200_000;

// ---- songs --------------------------------------------------------------------------------------------------

/// `Song 7`, with one file at the first server.
pub fn song(id: i64) -> Track {
    let artist = |id, name: &str| ArtistRef {
        id: ArtistId(id),
        name: name.into(),
    };
    Track {
        id: TrackId(id),
        title: format!("Song {id}"),
        artists: vec![artist(1, "Nova Kei"), artist(2, "Mira")],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: LENGTH_MS,
        cover: None,
        versions: vec![version(id, 1)],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

/// The file of a song at this server. The first one has the better files.
pub fn version(song: i64, server: i64) -> TrackVersion {
    let (codec, bitrate_kbps) = if server == 1 {
        (Codec::Flac, 900)
    } else {
        (Codec::Mp3, 320)
    };
    TrackVersion {
        id: VersionId(song * 10 + server),
        source: SourceId(server),
        item: file(song, server),
        title: format!("Song {song}"),
        album: None,
        format: AudioFormat {
            codec,
            sample_rate_hz: Some(44_100),
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(bitrate_kbps),
        },
        size_bytes: None,
        availability: Availability::Online,
        gain: ReplayGain::default(),
    }
}

pub fn file(song: i64, server: i64) -> String {
    format!("{song}{}", if server == 1 { 'a' } else { 'b' })
}

pub fn tracks(songs: impl IntoIterator<Item = i64>) -> PlayTarget {
    PlayTarget::Tracks(songs.into_iter().map(TrackId).collect())
}

/// A server with a file of every song. It thinks for so long about every question.
pub fn server(number: i64, songs: i64, rt: &Arc<FakeRuntime>, needs_ms: u64) -> Arc<FakeProvider> {
    let like = library(1, 1).remove(0);
    let row = |song| {
        let item = file(song, number);
        RemoteTrack {
            path: Some(format!("/music/{item}")),
            item,
            ..like.clone()
        }
    };
    let server = FakeProvider::with((1..=songs).map(row).collect());
    Arc::new(server.id(SourceId(number)).latency(rt.clone(), needs_ms))
}

// ---- the other modules --------------------------------------------------------------------------------------

/// The library, and what other modules answer when the player asks them.
pub struct Shelf {
    rt: Arc<FakeRuntime>,
    songs: Mutex<BTreeMap<TrackId, Track>>,
    /// It takes so long to find the songs of a target.
    needs_ms: Mutex<u64>,
    more: Mutex<Vec<TrackId>>,
}

impl Shelf {
    /// With so many songs.
    pub fn new(rt: &Arc<FakeRuntime>, songs: i64) -> Arc<Self> {
        Arc::new(Self {
            rt: rt.clone(),
            songs: Mutex::new((1..=songs).map(|id| (TrackId(id), song(id))).collect()),
            needs_ms: Mutex::default(),
            more: Mutex::default(),
        })
    }

    pub fn get(&self, song: TrackId) -> Option<Track> {
        self.songs.lock().unwrap().get(&song).cloned()
    }

    pub fn edit(&self, song: i64, change: impl FnOnce(&mut Track)) {
        change(self.songs.lock().unwrap().get_mut(&TrackId(song)).unwrap());
    }

    pub fn put(&self, song: Track) {
        self.songs.lock().unwrap().insert(song.id, song);
    }

    pub fn remove(&self, song: i64) {
        self.songs.lock().unwrap().remove(&TrackId(song));
    }

    pub fn needs(&self, ms: u64) {
        *self.needs_ms.lock().unwrap() = ms;
    }

    /// The music goes on with these when the queue runs out.
    pub fn goes_on_with(&self, songs: impl IntoIterator<Item = i64>) {
        *self.more.lock().unwrap() = songs.into_iter().map(TrackId).collect();
    }
}

fn entry(song: &Track) -> QueueEntry {
    QueueEntry {
        track: song.id,
        album: None,
        artist: song.artists.first().map(|artist| artist.id),
        duration_ms: song.duration_ms,
        origin: ItemOrigin::Context,
        rating: None,
        last_played_at: None,
    }
}

impl Library for Shelf {
    fn expand(&self, what: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        let songs = self.songs.lock().unwrap();
        let list = match what {
            PlayTarget::Tracks(ids) => Ok(ids.iter().filter_map(|id| songs.get(id)).map(entry).collect()),
            // By title: 1, 10, 11, 2, 3.
            PlayTarget::List { .. } => {
                let mut all: Vec<&Track> = songs.values().collect();
                all.sort_by_cached_key(|song| song.title.clone());
                Ok(all.into_iter().map(entry).collect())
            }
            PlayTarget::Liked => Ok(Vec::new()),
            _ => Err(CoreError::new(ErrorCode::NotFound, "no songs under this name")),
        };
        let needs_ms = *self.needs_ms.lock().unwrap();
        Box::pin(async move {
            if needs_ms > 0 {
                self.rt.sleep_ms(needs_ms).await;
            }
            list
        })
    }

    fn track(&self, id: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        let missing = || CoreError::new(ErrorCode::NotFound, "no such song");
        Box::pin(ready(self.get(id).ok_or_else(missing)))
    }
}

/// Only the player is real.
pub struct Around {
    pub shelf: Arc<Shelf>,
    /// What has happened.
    pub told: Arc<Mutex<Vec<Event>>>,
    /// What there was to save when the player had stopped.
    pub saved: Arc<Mutex<Option<Saved>>>,
}

impl Modules for Around {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        match cx.part() {
            Part::System | Part::Queue | Part::Playback => Filled.start(cx),
            // It stands for everybody who listens, and stops after the player.
            Part::Scrobble => {
                let (mut events, told) = (cx.listen(), self.told.clone());
                Some(cx.spawn(async move {
                    while let Some(event) = events.recv().await {
                        told.lock().unwrap().push(event);
                    }
                }))
            }
            // It stops after the player as well, and then writes down where that was.
            Part::Session => {
                let (own, saved) = (cx.clone(), self.saved.clone());
                Some(cx.spawn(async move {
                    own.stopping().await;
                    *saved.lock().unwrap() = Some(playback::saved(&own));
                }))
            }
            _ => None,
        }
    }

    fn library(&self, _: &EngineCx) -> Arc<dyn Library> {
        self.shelf.clone()
    }

    fn plan<'a>(&'a self, _: &'a EngineCx, _: &'a Track, _: &'a Track) -> BoxFut<'a, Option<MixPlan>> {
        Box::pin(ready(None))
    }

    fn local<'a>(&'a self, _: &'a EngineCx, _: VersionId) -> BoxFut<'a, Option<StreamSource>> {
        Box::pin(ready(None))
    }

    fn more<'a>(&'a self, _: &'a EngineCx, _: &'a [TrackId]) -> BoxFut<'a, Vec<TrackId>> {
        Box::pin(ready(self.shelf.more.lock().unwrap().clone()))
    }
}
