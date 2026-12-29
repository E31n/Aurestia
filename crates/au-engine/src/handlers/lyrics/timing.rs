//! The listener serializes timing changes with new lyrics and translations.

use std::sync::Arc;

use au_contracts::engine::LyricsSlice;
use au_contracts::ids::TrackId;
use au_contracts::lyrics::LyricsDoc;
use au_lyrics::pipeline::timing_key;
use au_lyrics::timing::retime;

use super::Shared;
use crate::spine::EngineCx;

pub(super) async fn restore(shared: &Shared, track: TrackId, doc: &LyricsDoc, slice: &mut LyricsSlice) {
    let Some(key) = timing_key(doc) else { return };
    match shared
        .media
        .lyrics_timing(track, key.clone(), &doc.origin, doc.lang.as_deref())
        .await
    {
        Ok((offset, drift)) => {
            slice.offset_ms = offset;
            slice.drift_percent = drift;
        }
        Err(error) => tracing::debug!(track = track.0, code = ?error.code, "could not read lyrics timing"),
    }
    slice.timing_key = Some(key);
}

pub(super) async fn adjust(
    cx: &EngineCx,
    shared: &Shared,
    source: &LyricsDoc,
    track: TrackId,
    key: String,
    offset_ms: i32,
    drift_percent: Option<i32>,
) {
    let slice = cx.slices.lyrics.get();
    if slice.track != Some(track)
        || slice.timing_key.as_ref() != Some(&key)
        || cx.slices.playback.get().track.as_ref().map(|song| song.id) != Some(track)
    {
        return;
    }
    let drift = drift_percent.unwrap_or(slice.drift_percent);
    if let Err(error) = shared
        .media
        .save_lyrics_timing(track, key, offset_ms, drift, cx.rt.unix_ms())
        .await
    {
        cx.report(&error);
        return;
    }
    cx.slices.lyrics.update(|slice| {
        if drift != slice.drift_percent
            && let Some(doc) = &mut slice.doc
        {
            retime(Arc::make_mut(doc), source, drift);
        }
        slice.offset_ms = offset_ms;
        slice.drift_percent = drift;
    });
}
