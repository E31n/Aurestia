//! Writes metadata, cover and lyrics into our own downloaded copies.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::CoverData;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{CoverId, TrackId, VersionId};
use au_contracts::lyrics::{LyricsLayer, RawLyrics};
use au_contracts::model::{Album, Track, TrackVersion};
use au_contracts::provider::{RemoteTrack, SourceKind};
use au_contracts::rt::BoxFut;
use au_library::offline::TagHook;
use au_meta::write::write_tags;
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, StoredLyrics};
use au_store::sources::SourceRepo;

use crate::query::covers;
use crate::spine::EngineCx;

const COVER_PX: u32 = 1024;

pub(super) struct Hook {
    cx: EngineCx,
    tracks: Arc<Mutex<BTreeMap<VersionId, TrackId>>>,
}

impl Hook {
    pub(super) fn new(cx: EngineCx, tracks: Arc<Mutex<BTreeMap<VersionId, TrackId>>>) -> Self {
        Self { cx, tracks }
    }
}

impl TagHook for Hook {
    fn written<'a>(&'a self, version: VersionId, path: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        let cx = self.cx.clone();
        let tracks = self.tracks.clone();
        let path = path.to_owned();
        Box::pin(async move {
            let spawner = cx.rt.clone();
            spawner
                .spawn("download-tags", Box::pin(write(cx, tracks, version, path)))
                .detach();
            Ok(())
        })
    }
}

async fn write(cx: EngineCx, tracks: Arc<Mutex<BTreeMap<VersionId, TrackId>>>, version: VersionId, path: String) {
    let Some(track_id) = lock(&tracks).get(&version).copied() else {
        tracing::debug!(version = version.0, "no track is known for a finished download");
        return;
    };
    let db = match cx.db() {
        Ok(db) => db.clone(),
        Err(_) => return,
    };
    let library = LibraryRepo::new(db.clone());
    let track = match library.track(track_id).await {
        Ok(track) => track,
        Err(error) => {
            tracing::debug!(code = ?error.code, "a finished download's track could not be read");
            return;
        }
    };
    let Some(version_info) = track.versions.iter().find(|candidate| candidate.id == version).cloned() else {
        tracing::debug!(
            version = version.0,
            "a finished download's version is no longer in its song"
        );
        return;
    };
    match SourceRepo::new(db.clone()).get(version_info.source).await {
        Ok(source) if matches!(source.config.kind, SourceKind::Local) => return,
        Ok(_) => {}
        Err(error) if error.code == ErrorCode::NotFound => return,
        Err(error) => {
            tracing::debug!(code = ?error.code, "a finished download's source could not be read");
            return;
        }
    }
    let album = match track.album.as_ref() {
        Some(reference) => match library.album(reference.id).await {
            Ok(detail) => Some(detail.album),
            Err(error) => {
                tracing::debug!(code = ?error.code, "a finished download's album could not be read");
                None
            }
        },
        None => None,
    };
    let remote = remote_track(&track, &version_info, album.as_ref());
    let lyrics: Vec<RawLyrics> = match MediaRepo::new(db.clone()).lyrics(track_id).await {
        Ok(rows) => rows.into_iter().map(raw_lyrics).collect(),
        Err(error) => {
            tracing::debug!(code = ?error.code, "lyrics of a finished download could not be read");
            Vec::new()
        }
    };
    let cover = match track.cover.or_else(|| album.as_ref().and_then(|album| album.cover)) {
        Some(id) => cover_bytes(&cx, id).await,
        None => None,
    };
    match write_tags(Path::new(&path), &remote, cover.as_deref(), &lyrics) {
        Ok(()) => {}
        Err(first) if cover.is_some() => match write_tags(Path::new(&path), &remote, None, &lyrics) {
            Ok(()) => tracing::debug!(code = ?first.code, "a finished download's cover was left out"),
            Err(error) => {
                tracing::warn!(code = ?error.code, "a finished download's tags were not written");
            }
        },
        Err(error) => {
            tracing::warn!(code = ?error.code, "a finished download's tags were not written");
        }
    }
}

fn remote_track(track: &Track, version: &TrackVersion, album: Option<&Album>) -> RemoteTrack {
    let album_artist = album
        .and_then(|album| album.artist.as_ref())
        .map(|artist| artist.name.clone())
        .or_else(|| track.artists.first().map(|artist| artist.name.clone()));
    RemoteTrack {
        item: version.item.clone(),
        title: if version.title.trim().is_empty() {
            track.title.clone()
        } else {
            version.title.clone()
        },
        artists: track.artists.iter().map(|artist| artist.name.clone()).collect(),
        album: version
            .album
            .as_ref()
            .or(track.album.as_ref())
            .map(|album| album.title.clone()),
        album_artist,
        disc_no: track.disc_no,
        track_no: track.track_no,
        year: track.year,
        genres: track.genres.clone(),
        duration_ms: track.duration_ms,
        format: version.format,
        size_bytes: version.size_bytes,
        path: None,
        cover_key: None,
        mbid_recording: None,
        mbid_album: None,
        gain: version.gain,
        liked: None,
        rating: None,
        play_count: None,
        last_played_at: None,
        added_at: None,
        modified_at: None,
        compilation: album.map(|album| album.compilation),
    }
}

fn raw_lyrics(stored: StoredLyrics) -> RawLyrics {
    RawLyrics {
        format: stored.format,
        lang: stored.lang,
        body: stored.body,
        layer: LyricsLayer::Main,
    }
}

async fn cover_bytes(cx: &EngineCx, id: CoverId) -> Option<Vec<u8>> {
    let cache = match covers::covers(cx) {
        Ok(cache) => cache,
        Err(error) => {
            tracing::debug!(code = ?error.code, "the cover cache is not there");
            return None;
        }
    };
    match cache.get(id, COVER_PX).await {
        Ok(CoverData::Path(path)) => match cx.files.read(&path).await {
            Ok(bytes) => Some(bytes),
            Err(error) => {
                tracing::debug!(code = ?error.code, "a cached cover could not be read");
                None
            }
        },
        Ok(CoverData::Bytes(bytes)) => Some(bytes),
        Ok(_) => None,
        Err(error) => {
            tracing::debug!(code = ?error.code, "a cover for a finished download could not be read");
            None
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
