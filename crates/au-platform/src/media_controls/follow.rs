//! Follows the playback slice and the queue slice, and tells the system player what changed.

use std::sync::Arc;

use au_contracts::engine::{EngineApi, PlaybackSlice, PlayStatus, ShuffleMode};
use au_contracts::model::Track;

use super::{CoverPath, Gate, GateState, PlaybackState, Song, System, clear};

/// How far a position may be from where the song should be before it counts as a seek.
const SEEK_TOLERANCE_MS: u32 = 1_000;

struct ShownSong {
    track: Track,
    duration_ms: u32,
    cover: Option<String>,
}

impl ShownSong {
    fn matches(&self, track: &Track, duration_ms: u32) -> bool {
        metadata_eq(&self.track, self.duration_ms, track, duration_ms)
    }

    fn song(&self) -> Song {
        Song {
            title: self.track.title.clone(),
            artist: self
                .track
                .artists
                .iter()
                .map(|artist| artist.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            album: self.track.album.as_ref().map(|album| album.title.clone()),
            cover: self.cover.clone(),
            duration_ms: self.duration_ms,
        }
    }
}

fn metadata_eq(left: &Track, left_duration_ms: u32, right: &Track, right_duration_ms: u32) -> bool {
    left.id == right.id
        && left.title == right.title
        && left.artists == right.artists
        && left.album == right.album
        && left.cover == right.cover
        && left_duration_ms == right_duration_ms
}

fn current_song(slice: &PlaybackSlice) -> Option<(&Track, u32)> {
    if matches!(slice.status, PlayStatus::Idle | PlayStatus::Failed) {
        return None;
    }
    let track = slice.track.as_ref()?;
    let duration_ms = if slice.duration_ms > 0 {
        slice.duration_ms
    } else {
        track.duration_ms
    };
    Some((track, duration_ms))
}

fn desired_playback(slice: &PlaybackSlice, active: bool, position_ms: u32) -> PlaybackState {
    if !active {
        return PlaybackState::Stopped;
    }
    match slice.status {
        PlayStatus::Paused => PlaybackState::Paused { position_ms },
        // Loading and Buffering are on their way to playing; the system button stays on pause.
        PlayStatus::Playing | PlayStatus::Loading | PlayStatus::Buffering => PlaybackState::Playing { position_ms },
        PlayStatus::Idle | PlayStatus::Failed => PlaybackState::Stopped,
        _ => PlaybackState::Paused { position_ms },
    }
}

pub(super) async fn follow(
    engine: Arc<dyn EngineApi>,
    system: Arc<dyn System>,
    covers: impl CoverPath,
    gate: Arc<Gate>,
) {
    let mut playback = engine.slices().playback.clone();
    let mut queue = engine.slices().queue.clone();
    let mut queue_open = true;
    let mut shown: Option<ShownSong> = None;
    let mut previous: Option<Arc<PlaybackSlice>> = None;
    let mut last_volume: Option<f32> = None;
    let mut last_shuffle: Option<bool> = None;

    loop {
        let mut slice = playback.borrow_and_update().clone();

        let target = current_song(&slice).map(|(track, duration_ms)| (track.clone(), duration_ms));
        let song_changed = match &target {
            Some((track, duration_ms)) => !shown.as_ref().is_some_and(|shown| shown.matches(track, *duration_ms)),
            None => shown.is_some(),
        };

        if song_changed {
            let cover = match &target {
                Some((track, _)) => {
                    // The same cover is already shown when only the duration became known.
                    if shown.as_ref().is_some_and(|shown| shown.track.cover == track.cover) {
                        shown.as_ref().and_then(|shown| shown.cover.clone())
                    } else if let Some(id) = track.cover {
                        covers.cover_path(id).await
                    } else {
                        None
                    }
                }
                None => None,
            };
            if let Some((track, duration_ms)) = &target {
                let latest = playback.borrow().clone();
                let still_same = current_song(&latest).is_some_and(|(latest_track, latest_duration_ms)| {
                    metadata_eq(track, *duration_ms, latest_track, latest_duration_ms)
                });
                if !still_same {
                    continue;
                }
            }
            // Take the newest slice along with the cover just found.
            slice = playback.borrow_and_update().clone();
            let new_shown = target.map(|(track, duration_ms)| ShownSong {
                track,
                duration_ms,
                cover,
            });

            {
                let state = gate.lock();
                if matches!(*state, GateState::Closed) {
                    break;
                }
                let result = match &new_shown {
                    Some(shown) => {
                        let song = shown.song();
                        system.set_song(Some(&song))
                    }
                    None => system.set_song(None),
                };
                if let Err(error) = result {
                    tracing::warn!(%error, "the system player did not take the song");
                }
                shown = new_shown;
            }
        }

        let active = current_song(&slice).is_some();
        let position_ms = slice.position_at(engine.mono_ms());
        let desired = desired_playback(&slice, active, position_ms);

        let report_playback = match &previous {
            None => active,
            Some(prev) => {
                let was_active = current_song(prev).is_some();
                if active != was_active {
                    true
                } else if !active {
                    false
                } else {
                    let new_song = prev.play != slice.play
                        || prev.track.as_ref().map(|track| track.id)
                            != slice.track.as_ref().map(|track| track.id);
                    let status_changed = prev.status != slice.status;
                    let seeked = prev.position_at(slice.at_mono_ms).abs_diff(slice.position_ms) > SEEK_TOLERANCE_MS;
                    new_song || status_changed || seeked
                }
            }
        };

        {
            let state = gate.lock();
            if matches!(*state, GateState::Closed) {
                break;
            }
            if report_playback && let Err(error) = system.set_playback(desired) {
                tracing::warn!(%error, "the system player did not take the playback state");
            }
            let volume = slice.dsp.volume;
            if last_volume != Some(volume) {
                last_volume = Some(volume);
                if let Err(error) = system.set_volume(f64::from(volume)) {
                    tracing::warn!(%error, "the system player did not take the volume");
                }
            }
            if queue_open {
                let shuffle = queue.borrow_and_update().shuffle;
                let on = !matches!(shuffle, ShuffleMode::Off);
                if last_shuffle != Some(on) {
                    last_shuffle = Some(on);
                    if let Err(error) = system.set_shuffle(Some(on)) {
                        tracing::warn!(%error, "the system player did not take the shuffle state");
                    }
                }
            }
            previous = Some(slice);
        }

        let mut engine_lost = false;
        if queue_open {
            tokio::select! {
                result = playback.changed() => engine_lost = result.is_err(),
                result = queue.changed() => queue_open = result.is_ok(),
            }
        } else if playback.changed().await.is_err() {
            engine_lost = true;
        }
        if engine_lost {
            let state = gate.lock();
            if !matches!(*state, GateState::Closed) {
                clear(system.as_ref());
            }
            break;
        }
    }
}
