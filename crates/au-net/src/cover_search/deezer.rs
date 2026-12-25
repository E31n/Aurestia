//! Albums and songs from the Deezer API.

use au_contracts::error::{CoreError, ErrorCode};
use serde::Deserialize;
use url::Url;

use super::matching::{matches_song, parse_year, song_search_terms};
use super::{get_json, found_if_picture, matching, CoverService, Found, Wanted};

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    data: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    #[serde(default)]
    title: String,
    #[serde(default)]
    artist: Artist,
    #[serde(default, rename = "cover_xl")]
    cover_xl: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default)]
    duration: Option<i64>,
    #[serde(default)]
    album: Option<Album>,
}

#[derive(Deserialize)]
struct Album {
    #[serde(default, rename = "cover_xl")]
    cover_xl: Option<String>,
}

#[derive(Deserialize, Default)]
struct Artist {
    #[serde(default)]
    name: String,
}

pub(crate) async fn find(net: &crate::http::Net, wanted: &Wanted) -> Result<Option<Found>, CoreError> {
    if wanted.album.trim().is_empty() {
        return find_song(net, wanted).await;
    }
    let term = format!("{} {}", wanted.artist.trim(), wanted.subject().trim());
    if term.trim().is_empty() {
        return Ok(None);
    }
    let mut url = Url::parse("https://api.deezer.com/search/album")
        .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "the service address is not valid"))?;
    url.query_pairs_mut().append_pair("q", &term);
    let reply: Reply = get_json(net, url).await?;
    for item in reply.data {
        let year = item.release_date.as_deref().and_then(parse_year);
        if !matching::matches(wanted, &item.artist.name, &item.title, year) {
            continue;
        }
        let Some(raw) = item.cover_xl else {
            continue;
        };
        let Ok(art) = Url::parse(&raw) else {
            continue;
        };
        if let Some(found) = found_if_picture(net, art, CoverService::Deezer).await? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

async fn find_song(net: &crate::http::Net, wanted: &Wanted) -> Result<Option<Found>, CoreError> {
    for (artist, title) in song_search_terms(wanted) {
        let mut url = Url::parse("https://api.deezer.com/search")
            .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "the service address is not valid"))?;
        let query = format!("artist:\"{}\" track:\"{}\"", escape(&artist), escape(&title));
        url.query_pairs_mut().append_pair("q", &query);
        let reply: Reply = get_json(net, url).await?;
        for item in reply.data {
            let duration = item
                .duration
                .and_then(|secs| u32::try_from(secs.max(0)).ok())
                .and_then(|secs| secs.checked_mul(1_000));
            if !matches_song(wanted, &item.artist.name, &item.title, duration) {
                continue;
            }
            let Some(raw) = item.album.and_then(|album| album.cover_xl) else {
                continue;
            };
            let Ok(art) = Url::parse(&raw) else {
                continue;
            };
            if let Some(found) = found_if_picture(net, art, CoverService::Deezer).await? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(ch, '\\' | '"') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}
