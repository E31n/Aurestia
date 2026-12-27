//! Carries out what screens ask about lyrics.

use std::sync::Arc;

use au_contracts::engine::{LyricsIntent, SettingKey};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::{LyricLayers, LyricsOrigin, LyricsState};
use au_store::settings::SettingsRepo;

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
        LyricsIntent::SetText { body } => set_text(cx, &shared, &body).await,
        LyricsIntent::SetOffset { ms } => set_offset(cx, &shared, ms).await,
        LyricsIntent::SetLayers { layers } => set_layers(cx, &shared, layers).await,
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
    shared.finder.choose(&track, key).await?;
    let seq = shared.next_seq();
    lookup(shared, &track, play, seq).await;
    Ok(())
}

async fn set_text(cx: &EngineCx, shared: &Shared, body: &str) -> Result<(), CoreError> {
    let Some((play, track)) = current(cx) else {
        return Ok(());
    };
    let text = if body.trim().is_empty() { None } else { Some(body) };
    shared.finder.set_text(&track, text).await?;
    let seq = shared.next_seq();
    lookup(shared, &track, play, seq).await;
    Ok(())
}

async fn set_offset(cx: &EngineCx, shared: &Shared, ms: i32) -> Result<(), CoreError> {
    let Some((_, track)) = current(cx) else {
        return Ok(());
    };
    let slice = cx.slices.lyrics.get();
    let showing = slice.track == Some(track.id);
    if let Some(row) = shared.media.chosen_lyrics(track.id).await? {
        match shared
            .media
            .set_lyrics_offset(track.id, &row.origin, row.lang.as_deref(), ms)
            .await
        {
            Ok(()) => {}
            Err(error) if error.code == ErrorCode::NotFound => {
                tracing::debug!(track = track.id.0, "no stored lyrics row for the offset");
            }
            Err(error) => return Err(error),
        }
    } else if let Some(doc) = slice.doc.as_deref()
        && let Err(error) = shared
            .media
            .set_lyrics_offset(track.id, &doc.origin, doc.lang.as_deref(), ms)
            .await
    {
        tracing::debug!(track = track.id.0, code = ?error.code, "could not store the offset");
    }
    if showing {
        cx.slices.lyrics.update(|value| value.offset_ms = ms);
    }
    Ok(())
}

async fn set_layers(cx: &EngineCx, shared: &Shared, layers: LyricLayers) -> Result<(), CoreError> {
    let repo = SettingsRepo::new(shared.db.clone());
    let value = serde_json::to_value(layers).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
    repo.set(SettingKey::LyricsLayers, value).await?;
    let stored = repo.get(SettingKey::LyricsLayers).await?;
    cx.slices.settings.update(|settings| {
        let mut values = (*settings.values).clone();
        values.insert(SettingKey::LyricsLayers, stored);
        settings.values = Arc::new(values);
    });
    cx.slices.lyrics.update(|slice| slice.layers = layers);
    Ok(())
}
