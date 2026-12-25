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
    let content_type = response
        .headers
        .get("content-type")
        .unwrap_or("")
        .to_ascii_lowercase();
    let first = response
        .body
        .iter()
        .copied()
        .find(|byte| !byte.is_ascii_whitespace());
    let textual = content_type.contains("json")
        || content_type.contains("xml")
        || content_type.contains("html")
        || first.is_some_and(|byte| byte == b'{' || byte == b'<');
    if textual {
        parse_reply(&response, provider.id)?;
        return Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(provider.id));
    }
    if response.body.is_empty() {
        return Err(CoreError::new(ErrorCode::NotFound, "no cover").from_source(provider.id));
    }
    Ok(response.body)
}
