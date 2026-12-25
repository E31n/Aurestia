//! Lyrics from `GET /Audio/{itemId}/Lyrics`, passed to `au-lyrics` as structured lyrics.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, RawLyrics};
use au_contracts::platform::Service;
use au_net::http::Request;
use serde_json::Value;

use crate::JellyfinProvider;
use crate::client::attach;
use crate::invalid;

pub(crate) async fn lyrics(provider: &JellyfinProvider, item: &str) -> Result<Vec<RawLyrics>, CoreError> {
    let id = provider.id;
    let item = item.trim();
    if item.is_empty() {
        return Err(invalid(id, "empty Jellyfin item"));
    }
    let auth = provider.auth_info().await?;
    let url = provider.url_for(&["Audio", item, "Lyrics"])?;
    let mut request = Request::get(url, Service::Source(id));
    request
        .headers
        .insert("authorization", provider.auth_header(Some(&auth.token)));
    let response = match provider.get_response(request).await {
        Ok(response) => response,
        // Jellyfin answers 404 both for a missing item and for an item without lyrics.
        Err(error) if error.code == ErrorCode::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let value: Value = response.json().map_err(|error| attach(error, id))?;
    let has_lines = field(&value, "Lyrics")
        .and_then(Value::as_array)
        .is_some_and(|lines| !lines.is_empty());
    if !has_lines {
        return Ok(Vec::new());
    }
    let body = serde_json::to_string(&value)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "could not encode the lyrics").from_source(id))?;
    Ok(vec![RawLyrics {
        format: LyricsFormat::Structured,
        lang: None,
        body,
        layer: LyricsLayer::Main,
    }])
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    let object = value.as_object()?;
    object.get(name).or_else(|| {
        object
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value)
    })
}
