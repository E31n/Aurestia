//! Lyrics from `getLyricsBySongId`.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, RawLyrics};
use serde_json::Value;

use crate::SubsonicProvider;

pub(crate) async fn lyrics(provider: &SubsonicProvider, item: &str) -> Result<Vec<RawLyrics>, CoreError> {
    provider.ensure_extensions().await;
    let (extensions, _) = provider.extensions_snapshot();
    if !extensions.song_lyrics {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "the server does not offer lyrics by song id",
        )
        .from_source(provider.id));
    }
    let mut extra: Vec<(&str, &str)> = vec![("id", item)];
    if extensions.song_lyrics_v2 {
        extra.push(("enhanced", "true"));
    }
    let reply = provider.call_json("getLyricsBySongId", &extra).await?;
    let Some(list) = reply.lyrics_list else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in structured_entries(&list) {
        let body = serde_json::to_string(entry).map_err(|_| {
            CoreError::new(ErrorCode::Corrupt, "the server sent invalid lyrics").from_source(provider.id)
        })?;
        out.push(RawLyrics {
            format: LyricsFormat::Structured,
            lang: entry_lang(entry),
            body,
            layer: entry_layer(entry),
        });
    }
    Ok(out)
}

fn structured_entries(list: &Value) -> Vec<&Value> {
    if list.is_array() {
        return list.as_array().map(|items| items.iter().collect()).unwrap_or_default();
    }
    let Some(container) = list.as_object().and_then(|object| object.get("structuredLyrics")) else {
        return Vec::new();
    };
    match container {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![container],
        _ => Vec::new(),
    }
}

fn entry_lang(entry: &Value) -> Option<String> {
    let lang = entry.get("lang")?.as_str()?.trim();
    if lang.is_empty() || lang.eq_ignore_ascii_case("und") || lang.eq_ignore_ascii_case("xxx") {
        None
    } else {
        Some(lang.to_owned())
    }
}

fn entry_layer(entry: &Value) -> LyricsLayer {
    let kind = entry
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match kind.as_str() {
        "translation" => LyricsLayer::Translation,
        "pronunciation" | "phonetic" | "romanization" | "reading" => LyricsLayer::Reading,
        _ => LyricsLayer::Main,
    }
}
