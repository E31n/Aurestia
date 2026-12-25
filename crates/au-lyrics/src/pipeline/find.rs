//! The one lookup of a song across embedded tags, sidecar files, its servers and lrclib.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::lyrics::{LyricsChoice, LyricsFormat, LyricsOrigin, LyricsState, RawLyrics, SyncLevel};
use au_contracts::model::Track;
use au_contracts::rt::BoxFut;
use au_store::media::StoredLyrics;

use super::candidates::{self, Candidate};
use super::keys;
use super::places::{FindCtx, ServerLyrics, join_all};
use super::{Finder, FindResult, Gated, first_artist, has_key, lock};
use crate::lrclib::{Lookup, Query};

enum Fetched {
    Embedded(Result<Vec<RawLyrics>, CoreError>),
    Sidecar(Result<Vec<RawLyrics>, CoreError>),
    Server(Result<Vec<ServerLyrics>, CoreError>),
}

impl Finder {
    async fn is_miss(&self, track: TrackId, origin: &LyricsOrigin, now: UnixMs) -> bool {
        match self.media.lyrics_not_found(track, origin, now).await {
            Ok(missed) => missed,
            Err(error) => {
                tracing::warn!(
                    track = track.0,
                    origin = %keys::origin_tag(origin),
                    code = ?error.code,
                    "could not read a lyrics miss"
                );
                false
            }
        }
    }

    async fn mark_miss(&self, track: TrackId, origin: &LyricsOrigin, now: UnixMs) {
        if let Err(error) = self.media.mark_lyrics_not_found(track, origin, now).await {
            tracing::warn!(
                track = track.0,
                origin = %keys::origin_tag(origin),
                code = ?error.code,
                "could not remember a lyrics miss"
            );
        }
    }

    async fn all_sources_missed(&self, track: TrackId, sources: &BTreeSet<SourceId>, now: UnixMs) -> bool {
        if sources.is_empty() {
            return false;
        }
        for source in sources {
            let origin = LyricsOrigin::Server { source: *source };
            if !self.is_miss(track, &origin, now).await {
                return false;
            }
        }
        true
    }

    async fn save_candidate(&self, track: TrackId, candidate: &Candidate, now: UnixMs, chosen: bool) {
        let stored = candidates::to_stored(candidate, track, now, chosen);
        if let Err(error) = self.media.save_lyrics(stored).await {
            tracing::warn!(
                track = track.0,
                origin = %keys::origin_tag(&candidate.doc.origin),
                code = ?error.code,
                "could not save lyrics"
            );
        }
    }

    async fn save_instrumental_marker(&self, track: TrackId, now: UnixMs) {
        let stored = StoredLyrics {
            track,
            origin: LyricsOrigin::Lrclib,
            lang: None,
            format: LyricsFormat::Plain,
            body: String::new(),
            lines: Vec::new(),
            chosen: false,
            offset_ms: 0,
            fetched_at: now,
        };
        if let Err(error) = self.media.save_lyrics(stored).await {
            tracing::warn!(track = track.0, code = ?error.code, "could not remember an instrumental");
        }
    }

    /// Looks the song up, saving what it found, and returns the chosen lyrics with every choice there is.
    pub async fn find(&self, track: &Track, ctx: &FindCtx<'_>) -> FindResult {
        let now = self.rt.unix_ms();
        let online = self.online.load(Ordering::Relaxed);
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut stored_chosen: Option<String> = None;
        let mut instrumental_known = false;
        let mut failed = false;
        let mut deferred = false;

        match self.media.lyrics(track.id).await {
            Ok(rows) => {
                for row in rows {
                    if candidates::is_instrumental_marker(&row) {
                        instrumental_known = true;
                        continue;
                    }
                    let chosen = row.chosen;
                    match candidates::candidate_from_stored(row) {
                        Some(candidate) => {
                            if chosen {
                                stored_chosen = Some(candidate.key.clone());
                            }
                            candidates.push(candidate);
                        }
                        None => {
                            tracing::debug!(track = track.id.0, "stored lyrics could not be read");
                        }
                    }
                }
            }
            Err(error) => {
                tracing::warn!(track = track.id.0, code = ?error.code, "could not read stored lyrics");
                failed = true;
            }
        }
        let stored_best = candidates::best_auto(&candidates).map(|candidate| candidate.key.clone());
        let cached_embedded = candidates
            .iter()
            .any(|candidate| candidate.doc.origin == LyricsOrigin::Embedded);
        let cached_sidecar = candidates
            .iter()
            .any(|candidate| candidate.doc.origin == LyricsOrigin::Sidecar);
        let cached_server = candidates
            .iter()
            .any(|candidate| matches!(&candidate.doc.origin, LyricsOrigin::Server { .. }));
        let cached_lrclib = candidates
            .iter()
            .any(|candidate| candidate.doc.origin == LyricsOrigin::Lrclib);
        let sources: BTreeSet<SourceId> = track.versions.iter().map(|version| version.source).collect();

        let embedded_missed = if cached_embedded {
            false
        } else {
            self.is_miss(track.id, &LyricsOrigin::Embedded, now).await
        };
        let sidecar_missed = if cached_sidecar {
            false
        } else {
            self.is_miss(track.id, &LyricsOrigin::Sidecar, now).await
        };
        let server_missed = if cached_server {
            false
        } else {
            self.all_sources_missed(track.id, &sources, now).await
        };
        let lrclib_missed = if cached_lrclib || instrumental_known {
            false
        } else {
            self.is_miss(track.id, &LyricsOrigin::Lrclib, now).await
        };

        let ask_embedded = !cached_embedded && !embedded_missed;
        let ask_sidecar = !cached_sidecar && !sidecar_missed;
        let ask_server = online && !cached_server && !server_missed;
        let places = ctx.places;
        let mut futs: Vec<BoxFut<'_, Fetched>> = Vec::new();
        if ask_embedded {
            futs.push(Box::pin(async move { Fetched::Embedded(places.embedded(track).await) }));
        }
        if ask_sidecar {
            futs.push(Box::pin(async move { Fetched::Sidecar(places.sidecar(track).await) }));
        }
        if ask_server {
            futs.push(Box::pin(async move { Fetched::Server(places.server(track).await) }));
        }
        for fetched in join_all(futs).await {
            let Some(fetched) = fetched else {
                continue;
            };
            match fetched {
                Fetched::Embedded(reply) => match reply {
                    Ok(raw) => {
                        let docs = candidates::docs_from_raw(&raw, &LyricsOrigin::Embedded);
                        if docs.is_empty() {
                            self.mark_miss(track.id, &LyricsOrigin::Embedded, now).await;
                        } else {
                            candidates.extend(docs);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(track = track.id.0, code = ?error.code, "embedded lyrics failed");
                        failed = true;
                    }
                },
                Fetched::Sidecar(reply) => match reply {
                    Ok(raw) => {
                        let docs = candidates::docs_from_raw(&raw, &LyricsOrigin::Sidecar);
                        if docs.is_empty() {
                            self.mark_miss(track.id, &LyricsOrigin::Sidecar, now).await;
                        } else {
                            candidates.extend(docs);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(track = track.id.0, code = ?error.code, "sidecar lyrics failed");
                        failed = true;
                    }
                },
                Fetched::Server(reply) => match reply {
                    Ok(entries) => {
                        let mut answered: BTreeSet<SourceId> = BTreeSet::new();
                        for entry in entries {
                            answered.insert(entry.source);
                            let origin = LyricsOrigin::Server { source: entry.source };
                            let docs = candidates::docs_from_raw(&entry.raw, &origin);
                            if docs.is_empty() {
                                self.mark_miss(track.id, &origin, now).await;
                            } else {
                                candidates.extend(docs);
                            }
                        }
                        for source in &sources {
                            if !answered.contains(source) {
                                self.mark_miss(track.id, &LyricsOrigin::Server { source: *source }, now)
                                    .await;
                            }
                        }
                    }
                    Err(error) => {
                        tracing::warn!(track = track.id.0, code = ?error.code, "server lyrics failed");
                        failed = true;
                    }
                },
            }
        }

        let has_word = candidates
            .iter()
            .any(|candidate| candidate.doc.sync == SyncLevel::Word);
        let want_lrclib = online && !has_word && !cached_lrclib && !instrumental_known && !lrclib_missed;
        let mut new_instrumental = false;
        if want_lrclib {
            let background = ctx.background;
            let already = background && lock(&self.background).is_claimed(track.id);
            if already {
                deferred = true;
            } else {
                if background {
                    lock(&self.background).claim_song(track.id);
                }
                let gate = Gated::new(self, background);
                let query = Query {
                    artist: first_artist(track),
                    title: track.title.clone(),
                    album: track.album.as_ref().map(|album| album.title.clone()),
                    duration_ms: track.duration_ms,
                };
                let outcome = self.lrclib.lookup(&gate, &query).await;
                if background && !gate.sent() {
                    lock(&self.background).unclaim_song(track.id);
                }
                match outcome {
                    Ok(Lookup::Found(payload)) => {
                        if let Some(candidate) = candidates::from_payload(payload) {
                            candidates.push(candidate);
                        }
                    }
                    Ok(Lookup::Instrumental) => {
                        instrumental_known = true;
                        new_instrumental = true;
                    }
                    Ok(Lookup::NotFound) => {
                        self.mark_miss(track.id, &LyricsOrigin::Lrclib, now).await;
                    }
                    Err(error) if matches!(&error.code, ErrorCode::RateLimited { .. }) => {
                        tracing::debug!(track = track.id.0, "lrclib lookup was held back");
                        deferred = true;
                        failed = true;
                    }
                    Err(error) => {
                        tracing::warn!(track = track.id.0, code = ?error.code, "lrclib failed");
                        failed = true;
                    }
                }
            }
        }

        let candidates = candidates::dedupe(candidates);
        let manual = lock(&self.manual).get(&track.id).cloned();
        let user_key = candidates
            .iter()
            .find(|candidate| candidates::is_user(candidate))
            .map(|candidate| candidate.key.clone());
        let auto_key = candidates::best_auto(&candidates).map(|candidate| candidate.key.clone());
        let chosen_key: Option<String> = if let Some(key) = user_key {
            Some(key)
        } else if let Some(key) = manual.filter(|key| has_key(&candidates, key)) {
            Some(key)
        } else if let Some(key) = stored_chosen.clone().filter(|key| has_key(&candidates, key)) {
            if stored_best.as_deref() == Some(key.as_str()) {
                auto_key
            } else {
                Some(key)
            }
        } else {
            auto_key
        };

        let search_hits = lock(&self.search).get(&track.id).cloned().unwrap_or_default();
        let mut choices: Vec<LyricsChoice> = Vec::new();
        let mut seen_keys: BTreeSet<String> = BTreeSet::new();
        for candidate in &candidates {
            if !seen_keys.insert(candidate.key.clone()) {
                continue;
            }
            let found_as = search_hits
                .iter()
                .find(|hit| hit.candidate.key == candidate.key)
                .and_then(|hit| hit.choice.found_as.clone());
            choices.push(LyricsChoice {
                key: candidate.key.clone(),
                origin: candidate.doc.origin.clone(),
                sync: candidate.doc.sync,
                lang: candidate.doc.lang.clone(),
                found_as,
            });
        }
        for hit in &search_hits {
            if seen_keys.insert(hit.candidate.key.clone()) {
                choices.push(hit.choice.clone());
            }
        }
        if let Some(key) = chosen_key.as_deref()
            && let Some(index) = choices.iter().position(|choice| choice.key == key)
            && index > 0
        {
            let choice = choices.remove(index);
            choices.insert(0, choice);
        }

        let chosen_doc = chosen_key
            .as_deref()
            .and_then(|key| candidates.iter().find(|candidate| candidate.key == key))
            .map(|candidate| candidate.doc.clone());

        for candidate in candidates
            .iter()
            .filter(|candidate| candidate.fetched && chosen_key.as_deref() != Some(candidate.key.as_str()))
        {
            self.save_candidate(track.id, candidate, now, false).await;
        }
        if let Some(key) = chosen_key.as_deref()
            && let Some(candidate) = candidates.iter().find(|candidate| candidate.key == key)
        {
            if candidate.fetched {
                self.save_candidate(track.id, candidate, now, true).await;
            } else if stored_chosen.as_deref() != Some(key)
                && let Err(error) = self
                    .media
                    .choose_lyrics(track.id, &candidate.doc.origin, candidate.doc.lang.as_deref())
                    .await
            {
                tracing::warn!(track = track.id.0, code = ?error.code, "could not choose stored lyrics");
            }
        }
        if new_instrumental {
            self.save_instrumental_marker(track.id, now).await;
        }

        let offline_unknown = !online
            && ((!cached_lrclib && !instrumental_known && !lrclib_missed)
                || (!cached_server && !server_missed && !sources.is_empty()));
        let state = if chosen_doc.is_some() {
            LyricsState::Ready
        } else if instrumental_known {
            LyricsState::Instrumental
        } else if failed || deferred || offline_unknown {
            LyricsState::None
        } else {
            LyricsState::NotFound
        };
        FindResult {
            chosen: chosen_doc,
            choices,
            state,
        }
    }
}
