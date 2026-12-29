//! Fetching cover art.

use au_contracts::error::{CoreError, ErrorCode};

use crate::SubsonicProvider;
use crate::reply::parse_reply;

pub(crate) async fn cover(provider: &SubsonicProvider, key: &str, px: u32) -> Result<Vec<u8>, CoreError> {
    if key.trim().is_empty() {
        return Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(provider.id));
    }
    provider.ensure_extensions().await;
    let size = px.to_string();
    let mut extra: Vec<(&str, &str)> = vec![("id", key)];
    if px > 0 {
        extra.push(("size", size.as_str()));
    }
    let response = provider.send("getCoverArt", &extra, true).await?;
    let content_type = response.headers.get("content-type").unwrap_or("").to_ascii_lowercase();
    let first = response.body.iter().copied().find(|byte| !byte.is_ascii_whitespace());
    let textual = content_type.contains("json")
        || content_type.contains("xml")
        || content_type.contains("html")
        || first.is_some_and(|byte| byte == b'{' || byte == b'<');
    if textual {
        parse_reply(&response, provider.id)?;
        return Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(provider.id));
    }
    if response.body.is_empty() || placeholder(&response.body) {
        return Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(provider.id));
    }
    Ok(response.body)
}

// Placeholder fingerprints from sympHH (Ichi-Kawaii, GPL-3.0-only). See NOTICE.md.
// Exact stand-ins returned by Navidrome. Do not reject real monochrome artwork.
fn placeholder(bytes: &[u8]) -> bool {
    use md5::{Digest as _, Md5};
    let expected = match bytes.len() {
        69_228 => "83d193cefca2810f217cffd533241508",
        17_464 => "4b0f367782816e4fc2f30c1fb2ecbf06",
        300_162 => "7aa122cd523ed1f6a77aa512df21644d",
        4_601 => "91b81cd5b727d89bca279116332d89ce",
        _ => return false,
    };
    crate::auth::hex(&Md5::digest(bytes)) == expected
}

pub(crate) async fn bio(provider: &SubsonicProvider, name: &str) -> Result<Option<String>, CoreError> {
    let wanted = name.trim().to_lowercase();
    for folder in provider.folders().await? {
        let reply = provider
            .in_folder(
                folder,
                "search3",
                &[
                    ("query", name),
                    ("artistCount", "25"),
                    ("albumCount", "0"),
                    ("songCount", "0"),
                ],
            )
            .await?;
        let Some(page) = reply.search_result3 else { continue };
        for artist in page.artist {
            if artist.name.trim().to_lowercase() == wanted
                && let Some(id) = artist.id.and_then(crate::libraries::server_id)
            {
                let info = provider
                    .api_json("getArtistInfo2", &[("id", &id), ("count", "0")])
                    .await?
                    .artist_info;
                if let Some(text) = info
                    .and_then(|info| info.biography)
                    .as_deref()
                    .and_then(au_contracts::provider::biography_text)
                {
                    return Ok(Some(text));
                }
            }
        }
    }
    Ok(None)
}

pub(crate) async fn artists(
    provider: &SubsonicProvider,
) -> Result<std::collections::BTreeMap<String, String>, CoreError> {
    provider.ensure_extensions().await;
    let mut pictures = std::collections::BTreeMap::new();
    for folder in provider.folders().await? {
        pictures.extend(folder_artists(provider, folder).await?);
    }
    Ok(pictures)
}

async fn folder_artists(
    provider: &SubsonicProvider,
    folder: Option<&str>,
) -> Result<std::collections::BTreeMap<String, String>, CoreError> {
    let mut pictures = std::collections::BTreeMap::new();
    let mut first_artists = std::collections::BTreeSet::new();
    // getArtists can omit song-only credits. The quoted empty query asks for
    // all artists on servers that don't accept an empty string.
    let mut offset = 0;
    while offset < 1_000_000 {
        let result = provider
            .in_folder(
                folder,
                "search3",
                &[
                    ("query", "\"\""),
                    ("artistCount", "500"),
                    ("artistOffset", &offset.to_string()),
                    ("songCount", "0"),
                    ("albumCount", "0"),
                ],
            )
            .await;
        let page = match result {
            Ok(reply) => reply.search_result3,
            Err(_) if offset == 0 => break,
            Err(error) => return Err(error),
        };
        let Some(page) = page else {
            break;
        };
        let Some(first) = page.artist.first() else { break };
        let key = first.id.clone().and_then(crate::libraries::server_id);
        if !first_artists.insert((key, first.name.clone())) {
            break;
        }
        let count = page.artist.len();
        add(&mut pictures, page.artist);
        if folder.is_none() && count < 500 {
            break;
        }
        offset += count;
    }
    if pictures.is_empty()
        && let Some(index) = provider.in_folder(folder, "getArtists", &[]).await?.artists
    {
        add(&mut pictures, index.index.into_iter().flat_map(|group| group.artist));
    }
    Ok(pictures)
}

fn add(
    pictures: &mut std::collections::BTreeMap<String, String>,
    artists: impl IntoIterator<Item = crate::model::Artist>,
) {
    for artist in artists {
        if !artist.name.trim().is_empty()
            && let Some(key) = artist.cover_art.filter(|k| !k.trim().is_empty() && !k.contains('\0'))
        {
            pictures.entry(artist.name.trim().to_lowercase()).or_insert(key);
        }
    }
}
