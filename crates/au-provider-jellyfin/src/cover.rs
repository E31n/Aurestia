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
