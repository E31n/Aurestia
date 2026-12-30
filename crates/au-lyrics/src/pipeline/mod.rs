//! Finds the best lyrics: embedded tags, sidecar files, the track's server and lrclib, asked once and remembered.

mod candidates;
mod find;
mod keys;
mod places;
mod rate;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::lyrics::{LyricsChoice, LyricsDoc, LyricsFormat, LyricsOrigin, LyricsState, SyncLevel};
use au_contracts::model::Track;
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{Net, Request, Response};
use au_store::db::Db;
use au_store::media::MediaRepo;

use self::candidates::Candidate;
use self::rate::Background;
use crate::lrclib::{HttpClient, Lrclib};

pub use self::keys::timing_key;
pub use self::places::{FindCtx, Places, ServerLyrics};

/// What a lookup found.
#[derive(Clone, Debug, PartialEq)]
pub struct FindResult {
    pub chosen: Option<LyricsDoc>,
    pub choices: Vec<LyricsChoice>,
    pub state: LyricsState,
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
    prefer_online: AtomicBool,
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

impl<'a> Gated<'a> {
    fn new(finder: &'a Finder, background: bool) -> Self {
        Self {
            finder,
            background,
            sent: AtomicBool::new(false),
        }
    }

    fn sent(&self) -> bool {
        self.sent.load(Ordering::Relaxed)
    }
}

impl HttpClient for Gated<'_> {
    fn send(&self, request: Request) -> BoxFut<'_, Result<Response, CoreError>> {
        let finder = self.finder;
        let background = self.background;
        Box::pin(async move {
            if !finder.online.load(Ordering::Relaxed) {
                return Err(CoreError::new(ErrorCode::Offline, "online lyrics disabled"));
            }
            if background && !finder.reserve_background() {
                return Err(CoreError::new(
                    ErrorCode::RateLimited { retry_after_ms: None },
                    "the background lyrics budget is spent",
                ));
            }
            self.sent.store(true, Ordering::Relaxed);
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
            prefer_online: AtomicBool::new(true),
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

    /// This ranks sources independently of whether network access is allowed.
    pub fn set_prefer_online(&self, prefer: bool) {
        self.prefer_online.store(prefer, Ordering::Relaxed);
    }

    /// A manual source switch overrides the preference for this play only.
    pub fn clear_selection(&self, track: TrackId) {
        lock(&self.manual).remove(&track);
    }

    fn reserve_background(&self) -> bool {
        let now = self.rt.mono_ms();
        lock(&self.background).reserve(now)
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
        // A fresh user query replaces the previous suggestions for this song.
        // Keep saved selections, which live independently in the database.
        lock(&self.search).remove(&track.id);
        if !self.online.load(Ordering::Relaxed) {
            return Vec::new();
        }
        let gate = Gated::new(self, false);
        // The search dialog asks for title and artist only. Never silently
        // constrain an edited query to the currently playing album.
        let hits = match self.lrclib.search(&gate, artist, title, None).await {
            Ok(hits) => hits,
            Err(error) => {
                tracing::warn!(code = ?error.code, "lrclib search failed");
                return Vec::new();
            }
        };
        let mut results: Vec<CachedHit> = Vec::new();
        for hit in hits {
            let Some(payload) = hit.lyrics else {
                continue;
            };
            let Some(mut candidate) = candidates::from_payload(payload) else {
                continue;
            };
            let label = [hit.artist.trim(), hit.title.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" - ");
            candidate.found_as = Some(label.clone());
            let choice = LyricsChoice {
                key: candidate.key.clone(),
                origin: candidate.doc.origin.clone(),
                sync: candidate.doc.sync,
                lang: candidate.doc.lang.clone(),
                found_as: Some(label),
            };
            if !results.iter().any(|existing| existing.candidate.key == candidate.key) {
                results.push(CachedHit { candidate, choice });
            }
        }
        let added = results.iter().map(|result| result.choice.clone()).collect();
        lock(&self.search).insert(track.id, results);
        added
    }

    /// The user's own lyrics. `None` or blank removes them.
    pub async fn set_text(&self, track: &Track, text: Option<&str>) -> Result<(), CoreError> {
        let Some(body) = text.filter(|body| !body.trim().is_empty()) else {
            self.media.remove_lyrics(track.id, &LyricsOrigin::User, None).await?;
            self.clear_selection(track.id);
            return Ok(());
        };
        let mut doc = crate::lrc::parse_lrc(body);
        // Metadata and empty timing marks are not an instruction to erase a saved version.
        if !doc.lines.iter().any(|line| !line.text.trim().is_empty()) {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "no lyric text in the supplied lines",
            ));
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
        self.clear_selection(track.id);
        Ok(())
    }
}
