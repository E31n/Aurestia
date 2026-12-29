//! lrclib.net: finding numbered lyrics online.

mod original;
mod parse;
mod speed;

pub use parse::{LyricsPayload, SearchHit};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::SyncLevel;
use au_contracts::platform::Service;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};
use au_net::http::{Request, Response, Retry};
use url::Url;

use self::parse::{Entry, parse_entry};

pub const DEFAULT_BASE_URL: &str = "https://lrclib.net";
const MAX_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

/// The name lrclib asks clients to send: the app and its version, nothing else.
pub fn client_name() -> String {
    format!("Aurestia/{}", env!("CARGO_PKG_VERSION"))
}

/// Where HTTP requests go. The finder wraps it to apply the background limits.
pub trait HttpClient: MaybeSend + MaybeSync {
    fn send(&self, request: Request) -> BoxFut<'_, Result<Response, CoreError>>;
}

/// What to look up on lrclib.
#[derive(Clone, Debug)]
pub struct Query {
    pub artist: String,
    pub title: String,
    pub album: Option<String>,
    /// 0: not known.
    pub duration_ms: u32,
}

/// What lrclib knew about a song.
pub enum Lookup {
    Found(LyricsPayload),
    Instrumental,
    NotFound,
}

#[derive(Clone, Debug)]
pub struct Lrclib {
    base_url: String,
}

impl Default for Lrclib {
    fn default() -> Self {
        Self::new()
    }
}

impl Lrclib {
    pub fn new() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.to_owned(),
        }
    }

    pub fn with_base_url(base_url: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
        }
    }

    fn url(&self, path: &str) -> Result<Url, CoreError> {
        let text = format!("{}{path}", self.base_url.trim_end_matches('/'));
        Url::parse(&text).map_err(|_| CoreError::new(ErrorCode::Internal, "the lrclib address is invalid"))
    }

    fn request(url: Url) -> Request {
        let mut request = Request::get(url, Service::Lrclib);
        request.max_bytes = Some(MAX_RESPONSE_BYTES);
        // One lookup, one request (plus the documented search after 404). A failure is retried by a later find.
        request.retry = Retry::NONE;
        let agent = client_name();
        #[cfg(not(target_family = "wasm"))]
        request.headers.insert("user-agent", agent);
        #[cfg(target_family = "wasm")]
        request.headers.insert("lrclib-client", agent);
        request
    }

    fn get_url(&self, query: &Query) -> Result<Url, CoreError> {
        let mut url = self.url("/api/get")?;
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("artist_name", &query.artist);
            pairs.append_pair("track_name", &query.title);
            if let Some(album) = query.album.as_deref().filter(|album| !album.trim().is_empty()) {
                pairs.append_pair("album_name", album);
            }
            let seconds = query.duration_ms.saturating_add(500) / 1000;
            pairs.append_pair("duration", &seconds.to_string());
        }
        Ok(url)
    }

    fn search_url(&self, artist: &str, title: &str, album: Option<&str>) -> Result<Url, CoreError> {
        let mut url = self.url("/api/search")?;
        {
            let mut pairs = url.query_pairs_mut();
            if !artist.trim().is_empty() {
                pairs.append_pair("artist_name", artist.trim());
            }
            pairs.append_pair("track_name", title.trim());
            if let Some(album) = album.filter(|album| !album.trim().is_empty()) {
                pairs.append_pair("album_name", album);
            }
        }
        Ok(url)
    }

    /// Looks one song up. `thorough` is for the song somebody listens to: when nothing is there under its title, it asks
    /// what the song is called at home and looks again.
    pub async fn lookup(&self, http: &dyn HttpClient, query: &Query, thorough: bool) -> Result<Lookup, CoreError> {
        let mut found = self.look(http, query).await?;
        if thorough && matches!(found, Lookup::NotFound) {
            match original::at_home(http, query).await {
                Ok(Some(home)) => found = self.look(http, &home).await?,
                Ok(None) => {}
                Err(error) => tracing::debug!(code = ?error.code, "the original title could not be looked up"),
            }
        }
        Ok(match found {
            Lookup::Found(payload) if self.is_mistimed(http, query, &payload).await => {
                Lookup::Found(speed::without_times(payload))
            }
            other => other,
        })
    }

    /// Whether the lines have the times of another version of the song.
    async fn is_mistimed(&self, http: &dyn HttpClient, query: &Query, payload: &LyricsPayload) -> bool {
        if speed::runs_past(&payload.doc, query.duration_ms) {
            return true;
        }
        let changed = speed::is_changed(&query.title) || query.album.as_deref().is_some_and(speed::is_changed);
        if !changed || payload.doc.sync == SyncLevel::None {
            return false;
        }
        let title = speed::plain_title(&query.title);
        let entries = async {
            let request = Self::request(self.search_url(&query.artist, &title, None)?);
            http.send(request).await?.json::<Vec<Entry>>()
        };
        let Ok(entries) = entries.await else { return false };
        let artist = parse::normalize(&query.artist);
        let title = parse::normalize(&title);
        entries.into_iter().any(|entry| {
            let normal = entry
                .track_name
                .as_deref()
                .is_some_and(|name| parse::normalize(name) == title)
                && entry
                    .artist_name
                    .as_deref()
                    .is_some_and(|name| parse::normalize(name) == artist)
                && entry
                    .duration
                    .is_some_and(|length| speed::other_length(length, query.duration_ms));
            normal
                && matches!(parse_entry(entry), Lookup::Found(other) if speed::has_times_of(&payload.doc, &other.doc))
        })
    }

    /// `GET /api/get`, and after a 404 one `GET /api/search` checked by the match rules.
    async fn look(&self, http: &dyn HttpClient, query: &Query) -> Result<Lookup, CoreError> {
        // `/api/get` refuses a song without a length.
        if query.duration_ms == 0 {
            return self.search_after_miss(http, query).await;
        }
        let request = Self::request(self.get_url(query)?);
        match http.send(request).await {
            Ok(response) => {
                let entry: Entry = response.json()?;
                Ok(parse_entry(entry))
            }
            Err(error) if matches!(&error.code, ErrorCode::NotFound) => self.search_after_miss(http, query).await,
            Err(error) => Err(error),
        }
    }

    async fn search_after_miss(&self, http: &dyn HttpClient, query: &Query) -> Result<Lookup, CoreError> {
        // The exact lookup already tried the album. Compilations and singles
        // can share a recording; still require artist, title and duration here.
        let request = Self::request(self.search_url(&query.artist, &query.title, None)?);
        let response = http.send(request).await?;
        let entries: Vec<Entry> = response.json()?;
        let mut instrumental = false;
        let mut best: Option<LyricsPayload> = None;
        for entry in entries {
            if !parse::matches(&entry, query) {
                continue;
            }
            match parse_entry(entry) {
                Lookup::Found(payload) => {
                    let better = best.as_ref().is_none_or(|current| payload.doc.sync > current.doc.sync);
                    if better {
                        best = Some(payload);
                    }
                }
                Lookup::Instrumental => instrumental = true,
                Lookup::NotFound => {}
            }
        }
        if let Some(payload) = best {
            Ok(Lookup::Found(payload))
        } else if instrumental {
            Ok(Lookup::Instrumental)
        } else {
            Ok(Lookup::NotFound)
        }
    }

    /// Every playable result for a search the user started. Not narrowed by duration or artist.
    pub async fn search(
        &self,
        http: &dyn HttpClient,
        artist: &str,
        title: &str,
        album: Option<&str>,
    ) -> Result<Vec<SearchHit>, CoreError> {
        let title = title.trim();
        if title.is_empty() {
            return Ok(Vec::new());
        }
        let mut artist = artist.trim();
        let mut hits = self.manual_hits(http, artist, title, album).await?;
        // Credits on soundtracks often differ from the artist in the file.
        // Only broaden explicit searches: the listener chooses a recording.
        if hits.is_empty() && (!artist.is_empty() || album.is_some_and(|a| !a.trim().is_empty())) {
            artist = "";
            hits = self.manual_hits(http, artist, title, None).await?;
        }
        // English search adapted from sympHH (Ichi-Kawaii, GPL-3.0-only). See NOTICE.md.
        // A normal search caps at 20 copies and can also be filtered by
        // album. Translation uploads often belong to a different album.
        let base = parse::normalize(title);
        if !hits.is_empty() && !base.is_empty() && !base.split_whitespace().any(|word| word == "english") {
            let labelled = format!("{base} english");
            let url = self.search_url(artist, &format!("{} English", title.trim()), None)?;
            if let Ok(response) = http.send(Self::request(url)).await
                && let Ok(entries) = response.json::<Vec<Entry>>()
            {
                for hit in entries.into_iter().map(parse::search_hit) {
                    let name = parse::normalize(&hit.title);
                    if (name == labelled || name == format!("{labelled} translation"))
                        && let Some(payload) = &hit.lyrics
                        && !hits
                            .iter()
                            .any(|old| old.lyrics.as_ref().is_some_and(|l| l.body == payload.body))
                    {
                        hits.push(hit);
                    }
                }
            }
        }
        Ok(hits)
    }

    async fn manual_hits(
        &self,
        http: &dyn HttpClient,
        artist: &str,
        title: &str,
        album: Option<&str>,
    ) -> Result<Vec<SearchHit>, CoreError> {
        let url = self.search_url(artist, title, album)?;
        let response = http.send(Self::request(url)).await?;
        Ok(response
            .json::<Vec<Entry>>()?
            .into_iter()
            .map(parse::search_hit)
            .filter(|hit| hit.lyrics.is_some())
            .collect())
    }
}
