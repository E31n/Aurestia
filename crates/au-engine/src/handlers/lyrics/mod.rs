//! Lyrics of the current song.

mod intents;
mod listen;
mod places;
mod translate;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::LyricsIntent;
use au_contracts::error::CoreError;
use au_contracts::ids::TrackId;
use au_contracts::library::Readings;
use au_contracts::lyrics::LyricsDoc;
use au_contracts::model::Track;
use au_contracts::rt::TaskHandle;
use au_lyrics::pipeline::{FindCtx, FindResult, Finder};
use au_store::db::Db;
use au_store::media::MediaRepo;
use tokio::sync::mpsc;

use crate::spine::{EngineCx, ProviderSet};

pub(crate) const TRANSLATE_KEY: &str = "login:translate";

/// How far before the end of the playing song the next one is looked up.
const PREPARE_BEFORE_END_MS: u32 = 20_000;
/// How long the lookup waits for the player to tell the length of a song.
const LENGTH_WAIT_MS: u64 = 5_000;

#[derive(Default)]
pub(super) struct State {
    shared: Mutex<Option<Arc<Shared>>>,
}

pub(super) struct Shared {
    pub(super) finder: Finder,
    pub(super) providers: Arc<ProviderSet>,
    pub(super) media: MediaRepo,
    pub(super) db: Db,
    readings: Option<Arc<dyn Readings>>,
    pub(super) tx: mpsc::UnboundedSender<Message>,
    seq: AtomicU64,
}

pub(super) enum Message {
    #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
    ReadingsChanged,
    Preview {
        seq: u64,
        play: u64,
        track: TrackId,
        doc: LyricsDoc,
    },
    Translate {
        play: u64,
        track: TrackId,
    },
    Found {
        seq: u64,
        play: u64,
        track: TrackId,
        result: FindResult,
        offset_ms: i32,
    },
}

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub(super) fn next_seq(&self) -> u64 {
        self.seq.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    pub(super) fn is_latest(&self, seq: u64) -> bool {
        self.seq.load(Ordering::Relaxed) == seq
    }

    pub(super) fn send(&self, message: Message) {
        let _ = self.tx.send(message);
    }

    fn places(&self) -> places::SourcePlaces {
        places::SourcePlaces::new(self.providers.clone())
    }
}

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = cx.db().ok()?.clone();
    let net = cx.net().ok()?.clone();
    let (tx, rx) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared {
        finder: Finder::new(db.clone(), net, cx.rt.clone()),
        providers: cx.providers.clone(),
        media: MediaRepo::new(db.clone()),
        db,
        readings: cx.hooks.reading.clone(),
        tx,
        seq: AtomicU64::new(0),
    });
    *lock(&cx.state::<State>().shared) = Some(shared.clone());
    let hold = cx.hold();
    let playback = cx.slices.playback.watch();
    let queue = cx.slices.queue.watch();
    let settings = cx.slices.settings.watch();
    Some(cx.spawn(listen::run(cx.clone(), shared, playback, queue, settings, rx, hold)))
}

pub(crate) async fn handle(cx: &EngineCx, intent: LyricsIntent) -> Result<(), CoreError> {
    intents::handle(cx, intent).await
}

pub(super) fn shared(cx: &EngineCx) -> Option<Arc<Shared>> {
    lock(&cx.state::<State>().shared).clone()
}

pub(super) fn current(cx: &EngineCx) -> Option<(u64, Track)> {
    let playback = cx.slices.playback.get();
    let track = playback.track.clone()?;
    Some((playback.play, track))
}

pub(super) async fn lookup(shared: &Shared, track: &Track, play: u64, seq: u64) {
    let places = shared.places();
    let result = shared
        .finder
        .find_with_preview(
            track,
            &FindCtx {
                places: &places,
                background: false,
            },
            |doc| {
                shared.send(Message::Preview {
                    seq,
                    play,
                    track: track.id,
                    doc: doc.clone(),
                });
            },
        )
        .await;
    let offset_ms = stored_offset(shared, track.id, result.chosen.as_ref()).await;
    shared.send(Message::Found {
        seq,
        play,
        track: track.id,
        result,
        offset_ms,
    });
}

async fn stored_offset(shared: &Shared, track: TrackId, chosen: Option<&LyricsDoc>) -> i32 {
    if chosen.is_none() {
        return 0;
    }
    match shared.media.chosen_lyrics(track).await {
        Ok(Some(row)) => row.offset_ms,
        Ok(None) => 0,
        Err(error) => {
            tracing::debug!(track = track.0, code = ?error.code, "could not read the lyrics offset");
            0
        }
    }
}

/// Re-annotate the current song locally, without triggering another lookup.
#[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
pub(crate) fn readings_changed(cx: &EngineCx) {
    if let Some(shared) = shared(cx) {
        shared.send(Message::ReadingsChanged);
    }
}
