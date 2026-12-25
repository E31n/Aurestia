//! Albums and songs from the iTunes Search API.

use au_contracts::error::{CoreError, ErrorCode};
use serde::Deserialize;
use url::Url;

use super::matching::{matches_song, parse_year, song_search_terms, stores};
use super::{CoverService, Found, Wanted, found_if_picture, get_json, matching};

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    results: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    collection_name: String,
    #[serde(default)]
    track_name: Option<String>,
    #[serde(default, rename = "artworkUrl100")]
    artwork_url100: Option<String>,
    #[serde(default)]
    release_date: Option<String>,
    #[serde(default, rename = "trackTimeMillis")]
    track_time_millis: Option<i64>,
}

pub(crate) async fn find(net: &crate::http::Net, wanted: &Wanted) -> Result<Option<Found>, CoreError> {
    if wanted.album.trim().is_empty() {
        return find_song(net, wanted).await;
    }
    let term = format!("{} {}", wanted.artist.trim(), wanted.subject().trim());
    if term.trim().is_empty() {
        return Ok(None);
    }
    for store in stores(&[&term]) {
        let reply: Reply = get_json(net, search_url("album", &term, *store)?).await?;
        for item in reply.results {
            let year = item.release_date.as_deref().and_then(parse_year);
            if !matching::matches(wanted, &item.artist_name, &item.collection_name, year) {
                continue;
            }
            let Some(raw) = item.artwork_url100 else {
                continue;
            };
            if let Some(found) = artwork(net, &raw, CoverService::ITunes).await? {
                return Ok(Some(found));
            }
        }
    }
    Ok(None)
}

async fn find_song(net: &crate::http::Net, wanted: &Wanted) -> Result<Option<Found>, CoreError> {
    let terms = song_search_terms(wanted);
    for store in stores(&[&wanted.artist, &wanted.title]) {
        for (artist, title) in &terms {
            let reply: Reply = get_json(net, search_url("song", &format!("{artist} {title}"), *store)?).await?;
            for item in reply.results {
                let Some(track_name) = item.track_name else {
                    continue;
                };
                let duration = item.track_time_millis.and_then(|value| u32::try_from(value).ok());
                if !matches_song(wanted, &item.artist_name, &track_name, duration) {
                    continue;
                }
                let Some(raw) = item.artwork_url100 else {
                    continue;
                };
                if let Some(found) = artwork(net, &raw, CoverService::ITunes).await? {
                    return Ok(Some(found));
                }
            }
        }
    }
    Ok(None)
}

fn search_url(entity: &str, term: &str, store: Option<&str>) -> Result<Url, CoreError> {
    let mut url = Url::parse("https://itunes.apple.com/search")
        .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "the service address is not valid"))?;
    url.query_pairs_mut()
        .append_pair("media", "music")
        .append_pair("entity", entity)
        .append_pair("term", term)
        .append_pair("limit", "10");
    if let Some(store) = store {
        url.query_pairs_mut().append_pair("country", store);
    }
    Ok(url)
}

async fn artwork(net: &crate::http::Net, raw: &str, service: CoverService) -> Result<Option<Found>, CoreError> {
    let large = raw.replace("100x100bb", "1200x1200bb");
    let Ok(url) = Url::parse(&large) else {
        return Ok(None);
    };
    found_if_picture(net, url, service).await
}
