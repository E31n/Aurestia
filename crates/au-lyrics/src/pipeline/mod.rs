//! Finds the best lyrics: embedded tags, sidecar files, the track's server and lrclib, asked once and remembered.

mod candidates;
mod keys;
mod places;
mod rate;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs};
use au_contracts::lyrics::{
    LyricsChoice, LyricsDoc, LyricsFormat, LyricsOrigin, LyricsState, RawLyrics, SyncLevel,
};
use au_contracts::model::Track;
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{Net, Request, Response};
use au_store::db::Db;
use au_store::media::{MediaRepo, StoredLyrics};

use self::candidates::Candidate;
use self::places::join_all;
use self::rate::Background;
use crate::lrclib::{HttpClient, Lookup, Lrclib, Query};

pub use self::places::{FindCtx, Places, ServerLyrics};

/// What a lookup found.
#[derive(Clone, Debug, PartialEq)]
pub struct FindResult {
    pub chosen: Option<LyricsDoc>,
    pub choices: Vec<LyricsChoice>,
    pub state: LyricsState,
}

enum Fetched {
    Embedded(Result<Vec<RawLyrics>, CoreError>),
    Sidecar(Result<Vec<RawLyrics>, CoreError>),
    Server(Result<Vec<ServerLyrics>, CoreError>),
}

#[derive(Clone)]
struct CachedHit {
    candidate: Candidate,
    choice: LyricsChoice,
}

pub struct Finder {
    media: MediaRepo,
    net: Arc<Net>,
    rt: Arc<dyn Runtime>,
    lrclib: Lrclib,
    online: AtomicBool,
    background: Mutex<Background>,
    manual: Mutex<BTreeMap<TrackId, String>>,
    search: Mutex<BTreeMap<TrackId, Vec<CachedHit>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn first_artist(track: &Track) -> String {
    match track.artists.first() {
        Some(artist) => artist.name.clone(),
        None => String::new(),
    }
}

fn has_key(candidates: &[Candidate], key: &str) -> bool {
    candidates.iter().any(|candidate| candidate.key == key)
}

struct Gated<'a> {
    finder: &'a Finder,
    background: bool,
    sent: AtomicBool,
}

impl<'a> HttpClient for Gated<'a> {
    fn send(&self, request: Request) -> BoxFut<'_, Result<Response, CoreError>> {
        let finder = self.finder;
        let background = self.background;
        let sent = &self.sent;
        Box::pin(async move {
            if background && !finder.reserve_background() {
                return Err(CoreError::new(
                    ErrorCode::RateLimited {
                        retry_after_ms: None,
                    },
                    "the background lyrics budget is spent",
                ));
            }
            sent.store(true, Ordering::Relaxed);
            finder.net.send(request).await
        })
    }
}

impl Finder {
    pub fn new(db: Db, net: Arc<Net>, rt: Arc<dyn Runtime>) -> Self {
        Self {
            media: MediaRepo::new(db),
            net,
            rt,
            lrclib: Lrclib::new(),
            online: AtomicBool::new(true),
            background: Mutex::default(),
            manual: Mutex::default(),
            search: Mutex::default(),
        }
    }

    /// Another lrclib address, for tests. The real one is the default.
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.lrclib = Lrclib::with_base_url(base_url);
        self
    }

    /// `false` means `lyrics.online` is off: no request leaves the app.
    pub fn set_online(&self, online: bool) {
        self.online.store(online, Ordering::Relaxed);
    }

    fn reserve_background(&self) -> bool {
        let now = self.rt.mono_ms();
        lock(&self.background).reserve(now)
    }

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
                Fetched::Embedded(reply) => {
                    match reply {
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
                    }
                }
                Fetched::Sidecar(reply) => {
                    match reply {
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
                    }
                }
                Fetched::Server(reply) => {
                    match reply {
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
                    }
                }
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
                let gate = Gated {
                    finder: self,
                    background,
                    sent: AtomicBool::new(false),
                };
                let query = Query {
                    artist: first_artist(track),
                    title: track.title.clone(),
                    album: track.album.as_ref().map(|album| album.title.clone()),
                    duration_ms: track.duration_ms,
                };
                let outcome = self.lrclib.lookup(&gate, &query).await;
                if background && !gate.sent.load(Ordering::Relaxed) {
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

    /// Takes the choice named by `key`, whatever order the list is in now, and remembers it.
    pub async fn choose(&self, track: &Track, key: &str) -> Result<(), CoreError> {
        let now = self.rt.unix_ms();
        let rows = self.media.lyrics(track.id).await?;
        let mut found: Option<Candidate> = None;
        for row in rows {
            if candidates::is_instrumental_marker(&row) {
                continue;
            }
            if let Some(candidate) = candidates::candidate_from_stored(row)
                && candidate.key == key
            {
                found = Some(candidate);
                break;
            }
        }
        if let Some(candidate) = found {
            self.media
                .choose_lyrics(track.id, &candidate.doc.origin, candidate.doc.lang.as_deref())
                .await?;
            lock(&self.manual).insert(track.id, key.to_owned());
            return Ok(());
        }
        let hit = lock(&self.search)
            .get(&track.id)
            .and_then(|hits| hits.iter().find(|hit| hit.candidate.key == key).cloned());
        let hit = hit.ok_or_else(|| CoreError::new(ErrorCode::NotFound, "no lyrics have that key"))?;
        let stored = candidates::to_stored(&hit.candidate, track.id, now, true);
        self.media.save_lyrics(stored).await?;
        lock(&self.manual).insert(track.id, key.to_owned());
        Ok(())
    }

    /// A search the user started. Empty when online is off; an error answers empty and is not remembered.
    pub async fn search(&self, track: &Track, artist: &str, title: &str) -> Vec<LyricsChoice> {
        if !self.online.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let gate = Gated {
            finder: self,
            background: false,
            sent: AtomicBool::new(false),
        };
        let album = track.album.as_ref().map(|album| album.title.as_str());
        let hits = match self.lrclib.search(&gate, artist, title, album).await {
            Ok(hits) => hits,
            Err(error) => {
                tracing::warn!(code = ?error.code, "lrclib search failed");
                return Vec::new();
            }
        };
        let mut added = Vec::new();
        for hit in hits {
            let Some(payload) = hit.lyrics else {
                continue;
            };
            let Some(mut candidate) = candidates::from_payload(payload) else {
                continue;
            };
            let label = format!("{} - {}", hit.artist.trim(), hit.title.trim());
            candidate.found_as = Some(label.clone());
            let choice = LyricsChoice {
                key: candidate.key.clone(),
                origin: candidate.doc.origin.clone(),
                sync: candidate.doc.sync,
                lang: candidate.doc.lang.clone(),
                found_as: Some(label),
            };
            let cached = CachedHit {
                candidate,
                choice: choice.clone(),
            };
            let mut cache = lock(&self.search);
            let list = cache.entry(track.id).or_default();
            if !list
                .iter()
                .any(|existing| existing.candidate.key == cached.candidate.key)
            {
                list.push(cached);
            }
            added.push(choice);
        }
        added
    }

    /// The user's own lyrics. `None` or blank removes them.
    pub async fn set_text(&self, track: &Track, text: Option<&str>) -> Result<(), CoreError> {
        let body = text.filter(|body| !body.trim().is_empty());
        let Some(body) = body else {
            self.media.remove_lyrics(track.id, &LyricsOrigin::User, None).await?;
            return Ok(());
        };
        let mut doc = crate::lrc::parse_lrc(body);
        if doc.lines.is_empty() {
            self.media.remove_lyrics(track.id, &LyricsOrigin::User, None).await?;
            return Ok(());
        }
        doc.origin = LyricsOrigin::User;
        doc.lang = None;
        let format = match doc.sync {
            SyncLevel::None => LyricsFormat::Plain,
            SyncLevel::Word => LyricsFormat::EnhancedLrc,
            SyncLevel::Line => LyricsFormat::Lrc,
            _ => LyricsFormat::Lrc,
        };
        let candidate = candidates::from_doc(doc, format, body.to_owned(), &LyricsOrigin::User, false);
        let stored = candidates::to_stored(&candidate, track.id, self.rt.unix_ms(), true);
        self.media.save_lyrics(stored).await?;
        Ok(())
    }
}
