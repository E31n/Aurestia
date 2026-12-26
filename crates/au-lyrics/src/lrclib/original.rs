//! What a song is called at home. Shops abroad sell Asian songs under translated titles, and files are tagged with
//! those, but lyrics are filed under the original. Apple's catalogue has the same recording in the shop of each country.

use au_contracts::error::CoreError;
use au_contracts::platform::Service;
use au_net::http::{Request, Retry};
use serde::Deserialize;
use url::Url;

use super::parse::normalize;
use super::{HttpClient, MAX_RESPONSE_BYTES, Query};

const BASE: &str = "https://itunes.apple.com";
const TOLERANCE_MS: u32 = 3_000;

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    results: Vec<Song>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Song {
    #[serde(default)]
    track_id: u64,
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    track_time_millis: u32,
    #[serde(default)]
    primary_genre_name: String,
}

/// The same question with the names from home. `None` when there is nothing better to ask.
pub(super) async fn at_home(http: &dyn HttpClient, query: &Query) -> Result<Option<Query>, CoreError> {
    let title = normalize(&query.title);
    let artist = normalize(&query.artist);
    if query.duration_ms == 0 || title.is_empty() || !title.is_ascii() || artist.is_empty() {
        return Ok(None);
    }
    let term = format!("{} {}", query.artist, query.title);
    let abroad = ask(
        http,
        "/search",
        &[("term", &term), ("entity", "song"), ("limit", "10"), ("country", "US")],
    )
    .await?;
    let Some(song) = abroad.into_iter().find(|song| {
        song.track_id != 0
            && normalize(&song.track_name) == title
            && normalize(&song.artist_name) == artist
            && song.track_time_millis.abs_diff(query.duration_ms) <= TOLERANCE_MS
    }) else {
        return Ok(None);
    };
    let Some(country) = country(&song.primary_genre_name) else {
        return Ok(None);
    };
    let id = song.track_id.to_string();
    let home = ask(http, "/lookup", &[("id", &id), ("country", country)]).await?;
    Ok(home
        .into_iter()
        .find(|found| found.track_id == song.track_id && normalize(&found.track_name) != title)
        .filter(|found| !found.track_name.trim().is_empty())
        .map(|found| Query {
            artist: found.artist_name,
            title: found.track_name,
            album: None,
            duration_ms: query.duration_ms,
        }))
}

async fn ask(http: &dyn HttpClient, path: &str, fields: &[(&str, &str)]) -> Result<Vec<Song>, CoreError> {
    let mut url = Url::parse(BASE).and_then(|base| base.join(path)).map_err(|_| {
        CoreError::new(
            au_contracts::error::ErrorCode::Internal,
            "the shop's address is invalid",
        )
    })?;
    url.query_pairs_mut().extend_pairs(fields);
    // Part of looking for lyrics, so the switch for that is the one that counts.
    let mut request = Request::get(url, Service::Lrclib);
    request.max_bytes = Some(MAX_RESPONSE_BYTES);
    request.retry = Retry::NONE;
    Ok(http.send(request).await?.json::<Reply>()?.results)
}

/// Whose shop has the title in its own script. Any other genre has no second title, and nothing more is asked.
fn country(genre: &str) -> Option<&'static str> {
    let is = |words: &[&str]| words.iter().any(|word| genre.contains(word));
    // Before Korea: `HK-Pop` ends with `K-Pop`.
    if is(&["HK-Pop", "Cantopop"]) {
        Some("HK")
    } else if is(&["K-Pop", "Korean"]) {
        Some("KR")
    } else if is(&["Mandopop", "Chinese", "Taiwanese"]) {
        Some("TW")
    } else if is(&["J-Pop", "Anime", "Japanese", "Enka", "Kayokyoku"]) {
        Some("JP")
    } else {
        None
    }
}
