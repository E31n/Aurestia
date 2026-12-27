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

pub(crate) async fn artists(
    provider: &SubsonicProvider,
) -> Result<std::collections::BTreeMap<String, String>, CoreError> {
    provider.ensure_extensions().await;
    let mut pictures = std::collections::BTreeMap::new();
    let mut previous = None;
    // getArtists can omit song-only credits. The quoted empty query asks for
    // all artists on servers that don't accept an empty string.
    for offset in (0..1_000_000).step_by(500) {
        let result = provider
            .api_json(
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
        let first = page.artist.first().map(|a| a.name.clone());
        if previous == first {
            break;
        }
        previous = first;
        let count = page.artist.len();
        add(&mut pictures, page.artist);
        if count < 500 {
            break;
        }
    }
    if pictures.is_empty()
        && let Some(index) = provider.api_json("getArtists", &[]).await?.artists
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
