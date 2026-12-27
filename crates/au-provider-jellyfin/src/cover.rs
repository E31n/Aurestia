//! Album and track covers from the server's image endpoint.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::Service;
use au_net::http::Request;

use crate::JellyfinProvider;

const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

pub(crate) async fn cover(provider: &JellyfinProvider, key: &str, px: u32) -> Result<Vec<u8>, CoreError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(provider.id));
    }
    let auth = provider.auth_info().await?;
    let mut url = provider.url_for(&["Items", key, "Images", "Primary"])?;
    if px > 0 {
        let size = px.to_string();
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("maxWidth", &size);
        pairs.append_pair("maxHeight", &size);
    }
    let mut request = Request::get(url, Service::Source(provider.id));
    request
        .headers
        .insert("authorization", provider.auth_header(Some(&auth.token)));
    request.max_bytes = Some(MAX_IMAGE_BYTES);
    let response = provider.get_response(request).await?;
    Ok(response.body)
}

pub(crate) async fn artists(
    provider: &JellyfinProvider,
) -> Result<std::collections::BTreeMap<String, String>, CoreError> {
    let auth = provider.auth_info().await?;
    let mut pictures = std::collections::BTreeMap::new();
    let mut offset = 0;
    let mut previous = None;
    while offset < 1_000_000 {
        let mut url = provider.url_for(&["Artists"])?;
        url.query_pairs_mut()
            .append_pair("userId", &auth.user_id)
            .append_pair("startIndex", &offset.to_string())
            .append_pair("limit", "500")
            .append_pair("enableImages", "true")
            .append_pair("enableImageTypes", "Primary");
        let page: crate::dto::ItemsResult = provider.get_json(url, Some(&auth.token)).await?;
        let first = page.items.first().and_then(|item| item.id.clone());
        if previous == first {
            break;
        }
        previous = first;
        let count = page.items.len() as u32;
        for artist in page.items {
            if let (Some(id), Some(name), Some(tags)) = (artist.id, artist.name, artist.image_tags)
                && tags.get("Primary").is_some_and(|tag| !tag.trim().is_empty())
                && !name.trim().is_empty()
                && !id.is_empty()
                && !id.contains('\0')
            {
                pictures.insert(name.trim().to_lowercase(), id);
            }
        }
        offset += count;
        if page.total_record_count.map_or(count < 500, |total| offset >= total) {
            break;
        }
    }
    Ok(pictures)
}
