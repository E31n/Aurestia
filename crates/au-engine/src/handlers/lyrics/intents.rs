//! Carries out what screens ask about lyrics.

use au_contracts::engine::{LyricsIntent, SettingKey, SettingsIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::lyrics::{LyricLayers, LyricsOrigin, LyricsState};

use super::{Message, Shared, current, lookup};
use crate::spine::{EngineCx, unfilled};

pub(super) async fn handle(cx: &EngineCx, intent: LyricsIntent) -> Result<(), CoreError> {
    let Some(shared) = super::shared(cx) else {
        return unfilled();
    };
    match intent {
        LyricsIntent::Refetch => refetch(cx, &shared).await,
        LyricsIntent::Search { artist, title } => search(cx, &shared, &artist, &title).await,
        LyricsIntent::Select { key } => select(cx, &shared, &key).await,
        LyricsIntent::SetText { body } => set_text(cx, &shared, None, &body).await,
        LyricsIntent::SetTrackText { track, body } => set_text(cx, &shared, Some(track), &body).await,
        LyricsIntent::SetOffset { ms } => {
            let slice = cx.slices.lyrics.get();
            if let (Some(track), Some(key)) = (slice.track, slice.timing_key.clone()) {
                shared.send(Message::Adjust {
                    track,
                    key,
                    offset_ms: ms,
                    drift_percent: None,
                });
            }
            Ok(())
        }
        LyricsIntent::SetTiming {
            track,
            key,
            offset_ms,
            drift_percent,
        } => {
            shared.send(Message::Adjust {
                track,
                key,
                offset_ms,
                drift_percent: Some(drift_percent.clamp(-50, 50)),
            });
            Ok(())
        }
        LyricsIntent::SetLayers { layers } => set_layers(cx, layers).await,
        LyricsIntent::Translate => {
            if let Some((play, track)) = current(cx)
                && cx.slices.lyrics.get().track == Some(track.id)
            {
                shared.send(Message::Translate { play, track: track.id });
            }
            Ok(())
        }
        _ => unfilled(),
    }
}

async fn refetch(cx: &EngineCx, shared: &Shared) -> Result<(), CoreError> {
    let Some((play, track)) = current(cx) else {
        return Ok(());
    };
    let rows = shared.media.lyrics(track.id).await?;
    let kept: Vec<_> = rows
        .into_iter()
        .filter(|row| row.origin == LyricsOrigin::User || row.chosen)
        .collect();
    shared.media.clear_lyrics(track.id).await?;
    for row in kept {
        shared.media.save_lyrics(row).await?;
    }
    if current(cx).is_some_and(|(now, _)| play == now) {
        let seq = shared.next_seq();
        cx.slices.lyrics.update(|slice| slice.state = LyricsState::Loading);
        lookup(shared, &track, play, seq).await;
    }
    Ok(())
}

async fn search(cx: &EngineCx, shared: &Shared, artist: &str, title: &str) -> Result<(), CoreError> {
    let Some((play, track)) = current(cx) else {
        return Ok(());
    };
    let seq = shared.next_seq();
    cx.slices.lyrics.update(|slice| {
        if slice.track == Some(track.id) {
            slice.state = LyricsState::Loading;
        }
    });
    shared.finder.search(&track, artist, title).await;
    if !shared.is_latest(seq) {
        return Ok(());
    }
    lookup(shared, &track, play, seq).await;
    Ok(())
}

async fn select(cx: &EngineCx, shared: &Shared, key: &str) -> Result<(), CoreError> {
    let Some((play, track)) = current(cx) else {
        return Ok(());
    };
    let before = shared.seq.load(std::sync::atomic::Ordering::Relaxed);
    shared.finder.choose(&track, key).await?;
    if !shared.is_latest(before) {
        return Ok(());
    }
    let seq = shared.next_seq();
    lookup(shared, &track, play, seq).await;
    Ok(())
}

async fn set_text(cx: &EngineCx, shared: &Shared, expected: Option<TrackId>, body: &str) -> Result<(), CoreError> {
    let Some((play, track)) = current(cx) else {
        return Ok(());
    };
    if expected.is_some_and(|id| id != track.id) {
        return Err(CoreError::new(
            ErrorCode::Conflict,
            "the song changed before the lyric edit",
        ));
    }
    let before = shared.seq.load(std::sync::atomic::Ordering::Relaxed);
    let text = if body.trim().is_empty() { None } else { Some(body) };
    shared.finder.set_text(&track, text).await?;
    // A song change during the database write owns its own lookup.
    if !shared.is_latest(before) || cx.slices.playback.get().play != play {
        return Ok(());
    }
    let seq = shared.next_seq();
    lookup(shared, &track, play, seq).await;
    Ok(())
}

async fn set_layers(cx: &EngineCx, layers: LyricLayers) -> Result<(), CoreError> {
    let value = serde_json::to_value(layers).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
    crate::handlers::settings::handle(
        cx,
        SettingsIntent::Set {
            key: SettingKey::LyricsLayers,
            value,
        },
    )
    .await?;
    // A one-song translation may be visible even if the preference was already off.
    let layers = cx.slices.settings.get().lyrics_layers();
    cx.slices.lyrics.update(|slice| slice.layers = layers);
    Ok(())
}
