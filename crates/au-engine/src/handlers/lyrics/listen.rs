//! Follows the playing song, prepares the next one and keeps the slice in step.

use std::collections::BTreeSet;
use std::pin::pin;
use std::sync::Arc;

use au_contracts::engine::{LyricsSlice, PlayStatus, PlaybackSlice, QueueItem, QueueSlice, SettingsSlice};
use au_contracts::ids::TrackId;
use au_contracts::lyrics::{LyricLayers, LyricsState};
use au_contracts::model::Track;
use au_lyrics::pipeline::{FindCtx, FindResult};
use au_store::settings::SettingsRepo;
use tokio::sync::{mpsc, watch};

use super::translate::Translation;
use super::{LENGTH_WAIT_MS, Message, PREPARE_BEFORE_END_MS, Shared, lookup};
use crate::spine::{EngineCx, Hold};

pub(super) async fn run(
    cx: EngineCx,
    shared: Arc<Shared>,
    mut playback: watch::Receiver<Arc<PlaybackSlice>>,
    mut queue: watch::Receiver<Arc<QueueSlice>>,
    mut settings: watch::Receiver<Arc<SettingsSlice>>,
    mut results: mpsc::UnboundedReceiver<Message>,
    hold: Hold,
) {
    let stored = stored_choices(&shared).await;
    let layers = stored.lyrics_layers();
    let online = stored.lyrics_online() && !stored.privacy_offline_only();
    shared.finder.set_online(online);
    let prefer_online = stored.prefer_online_lyrics();
    shared.finder.set_prefer_online(prefer_online);
    let mut follow = Follow {
        shared,
        layers,
        online,
        prefer_online,
        playback: PlaybackSlice::default(),
        next: None,
        current_play: 0,
        current_track: None,
        prepared: BTreeSet::new(),
        translation: Translation::new(&stored),
    };
    follow.publish_idle(&cx);
    let current_settings = settings.borrow_and_update().clone();
    if !current_settings.values.is_empty() {
        follow.on_settings(&cx, &current_settings);
    }
    let current_queue = queue.borrow_and_update().clone();
    follow.on_queue(&cx, &current_queue);
    let current_playback = playback.borrow_and_update().clone();
    follow.on_playback(&cx, &current_playback);
    drop(hold);

    let mut stopping = pin!(cx.stopping());
    loop {
        let wait_ms = follow.wait_ms(&cx);
        let timer = cx.rt.sleep_ms(wait_ms.unwrap_or(1));
        tokio::select! {
            biased;
            () = &mut stopping => break,
            changed = playback.changed() => {
                if changed.is_err() {
                    break;
                }
                let slice = playback.borrow_and_update().clone();
                follow.on_playback(&cx, &slice);
            }
            changed = queue.changed() => {
                if changed.is_err() {
                    break;
                }
                let slice = queue.borrow_and_update().clone();
                follow.on_queue(&cx, &slice);
            }
            changed = settings.changed() => {
                if changed.is_err() {
                    break;
                }
                let slice = settings.borrow_and_update().clone();
                follow.on_settings(&cx, &slice);
            }
            Some(message) = results.recv() => follow.on_message(&cx, message).await,
            outcome = follow.translation.wait() => follow.translation.finish(&cx, outcome),
            _ = timer, if wait_ms.is_some() => follow.on_tick(&cx),
        }
    }
}

async fn stored_choices(shared: &Shared) -> SettingsSlice {
    match SettingsRepo::new(shared.db.clone()).all().await {
        Ok(values) => SettingsSlice {
            values: Arc::new(values),
            ..SettingsSlice::default()
        },
        Err(error) => {
            tracing::debug!(code = ?error.code, "lyrics settings could not be read");
            SettingsSlice::default()
        }
    }
}

/// Some sources do not say how long a song is. The player knows it once the song is open, and with it the right version
/// of the lyrics is found. A song that stays closed is looked up without.
async fn with_length(cx: &EngineCx, mut song: Track, play: u64) -> Track {
    if song.duration_ms > 0 {
        return song;
    }
    let mut playback = cx.slices.playback.watch();
    let known = async {
        loop {
            let now = playback.borrow_and_update().clone();
            if now.play != play || now.duration_ms > 0 {
                return if now.play == play { now.duration_ms } else { 0 };
            }
            if playback.changed().await.is_err() {
                return 0;
            }
        }
    };
    tokio::select! {
        length = known => song.duration_ms = length,
        () = cx.rt.sleep_ms(LENGTH_WAIT_MS) => {}
    }
    song
}

struct Follow {
    shared: Arc<Shared>,
    layers: LyricLayers,
    translation: Translation,
    online: bool,
    prefer_online: bool,
    playback: PlaybackSlice,
    next: Option<QueueItem>,
    current_play: u64,
    current_track: Option<TrackId>,
    /// `(play, track)` of every next song already looked up ahead of time.
    prepared: BTreeSet<(u64, TrackId)>,
}

impl Follow {
    fn on_playback(&mut self, cx: &EngineCx, slice: &PlaybackSlice) {
        self.playback = slice.clone();
        let Some(track) = slice.track.as_ref() else {
            let changed = self.current_track.is_some() || self.current_play != slice.play;
            self.current_play = slice.play;
            self.current_track = None;
            self.prepared.clear();
            if changed {
                self.translation.reset();
                self.publish_idle(cx);
            }
            return;
        };
        if slice.play == self.current_play && Some(track.id) == self.current_track {
            self.maybe_prepare(cx);
            return;
        }
        self.current_play = slice.play;
        self.translation.reset();
        self.current_track = Some(track.id);
        self.shared.finder.clear_selection(track.id);
        self.prepared.retain(|(play, _)| *play == slice.play);
        let seq = self.shared.next_seq();
        cx.slices.lyrics.set(LyricsSlice {
            track: Some(track.id),
            state: LyricsState::Loading,
            layers: self.layers,
            ..LyricsSlice::default()
        });
        let shared = self.shared.clone();
        let song = track.clone();
        let play = slice.play;
        let own = cx.clone();
        cx.spawn(async move {
            let song = with_length(&own, song, play).await;
            lookup(&shared, &song, play, seq).await;
        })
        .detach();
        self.maybe_prepare(cx);
    }

    fn on_queue(&mut self, cx: &EngineCx, slice: &QueueSlice) {
        self.next = slice.next.first().cloned();
        self.maybe_prepare(cx);
    }

    fn on_settings(&mut self, cx: &EngineCx, slice: &SettingsSlice) {
        let layers = slice.lyrics_layers();
        if layers != self.layers {
            self.layers = layers;
            cx.slices.lyrics.update(|value| value.layers = layers);
        }
        self.translation.settings(cx, &self.shared, slice);
        let online = slice.lyrics_online() && !slice.privacy_offline_only();
        let prefer_online = slice.prefer_online_lyrics();
        let changed = prefer_online != self.prefer_online;
        let enabled = online && !self.online;
        self.online = online;
        self.prefer_online = prefer_online;
        self.shared.finder.set_online(online);
        self.shared.finder.set_prefer_online(prefer_online);
        if changed || enabled {
            self.prepared.clear();
            self.refresh_source(cx, changed);
        }
    }

    fn refresh_source(&mut self, cx: &EngineCx, preference_changed: bool) {
        let Some(mut track) = self.playback.track.clone() else {
            return;
        };
        if track.duration_ms == 0 {
            track.duration_ms = self.playback.duration_ms;
        }
        let slice = cx.slices.lyrics.get();
        if slice.track != Some(track.id) {
            return;
        }
        if preference_changed {
            self.shared.finder.clear_selection(track.id);
        } else if !self.prefer_online && slice.state != LyricsState::None {
            return;
        }
        let seq = self.shared.next_seq();
        if slice.doc.is_none() {
            cx.slices.lyrics.update(|value| value.state = LyricsState::Loading);
        }
        let shared = self.shared.clone();
        let play = self.playback.play;
        cx.spawn(async move {
            lookup(&shared, &track, play, seq).await;
        })
        .detach();
    }

    async fn on_message(&mut self, cx: &EngineCx, message: Message) {
        let (seq, play, track, result, preview) = match message {
            Message::Preview { seq, play, track, doc } => {
                if cx.slices.lyrics.get().doc.is_some() {
                    return;
                }
                let result = FindResult {
                    chosen: Some(doc),
                    state: LyricsState::Ready,
                    choices: Vec::new(),
                };
                (seq, play, track, result, true)
            }
            Message::Adjust {
                track,
                key,
                offset_ms,
                drift_percent,
            } => {
                if let Some(source) = self.translation.original.as_deref() {
                    super::timing::adjust(cx, &self.shared, source, track, key, offset_ms, drift_percent).await;
                }
                return;
            }
            #[cfg(all(feature = "ja", not(feature = "ja-embedded")))]
            Message::ReadingsChanged => {
                self.translation.refresh_readings(cx, &self.shared);
                return;
            }
            Message::Translate { play, track } => {
                if play == self.current_play && self.current_track == Some(track) {
                    self.translation.start(cx, &self.shared, true);
                }
                return;
            }
            Message::Found {
                seq,
                play,
                track,
                result,
            } => (seq, play, track, result, false),
        };
        if !self.shared.is_latest(seq) || play != self.current_play || Some(track) != self.current_track {
            return;
        }
        let mut slice = LyricsSlice {
            track: Some(track),
            state: result.state,
            choices: result.choices,
            layers: self.layers,
            ..LyricsSlice::default()
        };
        if let Some(doc) = result.chosen.as_ref() {
            super::timing::restore(&self.shared, track, doc, &mut slice).await;
            if !self.shared.is_latest(seq) || cx.slices.playback.get().play != play {
                return;
            }
        }
        self.translation.reset();
        slice.doc = result
            .chosen
            .map(|doc| self.translation.annotate(&self.shared, doc, slice.drift_percent));
        cx.slices.lyrics.set(slice);
        if !preview {
            self.translation.start(cx, &self.shared, false);
        }
    }

    fn on_tick(&mut self, cx: &EngineCx) {
        self.maybe_prepare(cx);
    }

    fn threshold(&self) -> Option<u32> {
        let duration = if self.playback.duration_ms > 0 {
            self.playback.duration_ms
        } else {
            self.playback.track.as_ref()?.duration_ms
        };
        if duration == 0 {
            return None;
        }
        Some(duration.saturating_sub(PREPARE_BEFORE_END_MS))
    }

    fn wait_ms(&self, cx: &EngineCx) -> Option<u64> {
        if self.playback.status != PlayStatus::Playing {
            return None;
        }
        let next = self.next.as_ref()?;
        if self.prepared.contains(&(self.playback.play, next.track)) {
            return None;
        }
        let threshold = self.threshold()?;
        let position = self.playback.position_at(cx.rt.mono_ms());
        if position >= threshold {
            return Some(0);
        }
        let speed = f64::from(self.playback.dsp.speed);
        if speed <= 0.0 {
            return None;
        }
        let remaining = threshold - position;
        Some(((f64::from(remaining) / speed).ceil() as u64).max(1))
    }

    fn maybe_prepare(&mut self, cx: &EngineCx) {
        if self.playback.status != PlayStatus::Playing {
            return;
        }
        let Some(next) = self.next.clone() else {
            return;
        };
        let Some(threshold) = self.threshold() else {
            return;
        };
        if self.playback.position_at(cx.rt.mono_ms()) < threshold {
            return;
        }
        let key = (self.playback.play, next.track);
        if !self.prepared.insert(key) {
            return;
        }
        let shared = self.shared.clone();
        let own = cx.clone();
        cx.spawn(async move {
            let library = own.library();
            let track: Track = match library.track(next.track).await {
                Ok(track) => track,
                Err(error) => {
                    tracing::debug!(
                        track = next.track.0,
                        code = ?error.code,
                        "could not load the next song for its lyrics"
                    );
                    return;
                }
            };
            let places = shared.places();
            let result = shared
                .finder
                .find(
                    &track,
                    &FindCtx {
                        places: &places,
                        background: true,
                    },
                )
                .await;
            tracing::debug!(track = next.track.0, state = ?result.state, "prepared the next lyrics");
        })
        .detach();
    }

    fn publish_idle(&self, cx: &EngineCx) {
        cx.slices.lyrics.set(LyricsSlice {
            layers: self.layers,
            ..LyricsSlice::default()
        });
    }
}
