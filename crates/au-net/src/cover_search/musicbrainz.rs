//! Release groups from MusicBrainz and pictures from the Cover Art Archive.

use au_contracts::error::{CoreError, ErrorCode};
use serde::Deserialize;
use url::Url;

use super::matching::parse_year;
use super::{CoverService, Found, Wanted, found_if_picture, get_json, matching};

#[derive(Deserialize)]
struct Reply {
    #[serde(rename = "release-groups", default)]
    release_groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    #[serde(default)]
    id: String,
    #[serde(default)]
    title: String,
    #[serde(rename = "first-release-date", default)]
    first_release_date: Option<String>,
    #[serde(rename = "artist-credit", default)]
    artist_credit: Vec<Credit>,
}

#[derive(Deserialize)]
struct Credit {
    #[serde(default)]
    name: String,
    #[serde(default)]
    joinphrase: Option<String>,
}

pub(crate) async fn find(net: &crate::http::Net, wanted: &Wanted) -> Result<Option<Found>, CoreError> {
    if let Some(mbid) = wanted.mbid.as_deref().map(str::trim).filter(|id| usable_id(id)) {
        return cover_art(net, mbid).await;
    }
    if wanted.album.trim().is_empty() {
        return Ok(None);
    }
    let artist = wanted.artist.trim();
    let subject = wanted.subject().trim();
    if artist.is_empty() || subject.is_empty() {
        return Ok(None);
    }
    let url = search_url(artist, subject)?;
    let reply: Reply = get_json(net, url).await?;
    for group in reply.release_groups {
        if !usable_id(&group.id) {
            continue;
        }
        let artist = credit_text(&group.artist_credit);
        let year = group.first_release_date.as_deref().and_then(parse_year);
        if !matching::matches(wanted, &artist, &group.title, year) {
            continue;
        }
        if let Some(found) = cover_art(net, &group.id).await? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

async fn cover_art(net: &crate::http::Net, mbid: &str) -> Result<Option<Found>, CoreError> {
    let text = format!("https://coverartarchive.org/release-group/{mbid}/front-1200");
    let url =
        Url::parse(&text).map_err(|_| CoreError::new(ErrorCode::InvalidInput, "the service address is not valid"))?;
    found_if_picture(net, url, CoverService::CoverArtArchive).await
}

fn search_url(artist: &str, subject: &str) -> Result<Url, CoreError> {
    let mut url = Url::parse("https://musicbrainz.org/ws/2/release-group/")
        .map_err(|_| CoreError::new(ErrorCode::InvalidInput, "the service address is not valid"))?;
    let query = format!("releasegroup:\"{}\" AND artist:\"{}\"", escape(subject), escape(artist));
    url.query_pairs_mut()
        .append_pair("query", &query)
        .append_pair("fmt", "json")
        .append_pair("limit", "5");
    Ok(url)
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

fn usable_id(text: &str) -> bool {
    !text.is_empty() && text.len() <= 64 && text.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-')
}

fn credit_text(credits: &[Credit]) -> String {
    let mut out = String::new();
    for (index, credit) in credits.iter().enumerate() {
        if index > 0
            && credits
                .get(index - 1)
                .and_then(|before| before.joinphrase.as_deref())
                .is_none()
        {
            out.push(' ');
        }
        out.push_str(&credit.name);
        if let Some(joinphrase) = &credit.joinphrase {
            out.push_str(joinphrase);
        }
    }
    out
}
