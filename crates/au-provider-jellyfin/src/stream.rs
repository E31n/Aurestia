//! Where a Jellyfin item plays from: the original file or a transcoded stream.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::platform::Private;
use au_contracts::provider::{StreamRequest, StreamSource};
use url::Url;

use crate::JellyfinProvider;
use crate::auth::AuthInfo;
use crate::dto::ItemDto;
use crate::invalid;
use crate::map::format_from_item;
use crate::time::ms_to_ticks;

pub(crate) async fn resolve(
    provider: &JellyfinProvider,
    item: &str,
    request: &StreamRequest,
) -> Result<StreamSource, CoreError> {
    let id = provider.id;
    let item = item.trim();
    if item.is_empty() {
        return Err(invalid(id, "empty Jellyfin item"));
    }
    let auth = provider.auth_info().await?;
    let mut details_url = provider.url_for(&["Items", item])?;
    {
        let mut pairs = details_url.query_pairs_mut();
        pairs.append_pair("userId", &auth.user_id);
        pairs.append_pair("fields", "MediaSources");
    }
    let details: ItemDto = provider.get_json(details_url, Some(&auth.token)).await?;
    let source = details
        .media_sources
        .as_deref()
        .and_then(|sources| sources.first())
        .ok_or_else(|| {
            CoreError::new(ErrorCode::MediaUnplayable, "this Jellyfin item has no audio stream").from_source(id)
        })?;
    let original_format = format_from_item(&details);
    let within_bitrate = match (request.max_kbps, original_format.bitrate_kbps) {
        (None, _) => true,
        (Some(max_kbps), Some(bitrate_kbps)) => bitrate_kbps <= max_kbps,
        (Some(_), None) => false,
    };
    let codec_ok = request.accept.is_empty() || request.accept.contains(&original_format.codec);
    let supports_direct =
        source.supports_direct_play.unwrap_or(false) || source.supports_direct_stream.unwrap_or(false);
    let direct = supports_direct && within_bitrate && codec_ok;
    let media_source_id = source
        .id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(item);
    let mut url = provider.url_for(&["Audio", item, "stream"])?;
    let (supports_range, content_length, format) = if direct {
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("static", "true");
            pairs.append_pair("mediaSourceId", media_source_id);
            pairs.append_pair("deviceId", &provider.config.device_id);
        }
        let content_length = source.size.and_then(|size| u64::try_from(size).ok());
        (true, content_length, original_format)
    } else {
        if source.supports_transcoding == Some(false) {
            let error = CoreError::new(
                ErrorCode::MediaUnplayable,
                "this Jellyfin server cannot transcode this item",
            );
            return Err(error.from_source(id));
        }
        let wanted = request
            .accept
            .iter()
            .copied()
            .find(|codec| transcode_target(*codec).is_some())
            .unwrap_or(Codec::Mp3);
        let (audio_codec, container) = transcode_target(wanted).unwrap_or(("mp3", "mp3"));
        {
            let mut pairs = url.query_pairs_mut();
            pairs.append_pair("container", container);
            pairs.append_pair("audioCodec", audio_codec);
            if let Some(max_kbps) = request.max_kbps {
                let rate = u64::from(max_kbps).saturating_mul(1_000);
                pairs.append_pair("audioBitRate", &rate.to_string());
            }
            if request.start_ms > 0 {
                pairs.append_pair("startTimeTicks", &ms_to_ticks(request.start_ms).to_string());
            }
            pairs.append_pair("enableAutoStreamCopy", "false");
            pairs.append_pair("mediaSourceId", media_source_id);
            pairs.append_pair("deviceId", &provider.config.device_id);
        }
        let format = AudioFormat {
            codec: wanted,
            sample_rate_hz: None,
            bit_depth: None,
            channels: original_format.channels,
            bitrate_kbps: request.max_kbps,
        };
        (false, None, format)
    };
    let url = finish_stream_url(url, &auth);
    let headers = stream_headers(provider, &auth);
    Ok(StreamSource::Http {
        url: Private::new(url.to_string()),
        headers,
        supports_range,
        content_length,
        expires_at: None,
        format,
    })
}

fn transcode_target(codec: Codec) -> Option<(&'static str, &'static str)> {
    match codec {
        Codec::Flac => Some(("flac", "flac")),
        Codec::Alac => Some(("alac", "m4a")),
        Codec::Wav => Some(("pcm_s16le", "wav")),
        Codec::Aiff => Some(("pcm_s16be", "aiff")),
        Codec::Mp3 => Some(("mp3", "mp3")),
        Codec::Aac | Codec::HeAac => Some(("aac", "aac")),
        Codec::Opus => Some(("opus", "opus")),
        Codec::Vorbis => Some(("vorbis", "ogg")),
        _ => None,
    }
}

#[cfg(not(target_family = "wasm"))]
fn stream_headers(provider: &JellyfinProvider, auth: &AuthInfo) -> Vec<au_contracts::provider::Header> {
    vec![au_contracts::provider::Header {
        name: "Authorization".into(),
        value: Private::new(provider.auth_header(Some(&auth.token))),
    }]
}

#[cfg(target_family = "wasm")]
fn stream_headers(_provider: &JellyfinProvider, _auth: &AuthInfo) -> Vec<au_contracts::provider::Header> {
    Vec::new()
}

#[cfg(not(target_family = "wasm"))]
fn finish_stream_url(url: Url, _auth: &AuthInfo) -> Url {
    url
}

#[cfg(target_family = "wasm")]
fn finish_stream_url(mut url: Url, auth: &AuthInfo) -> Url {
    // A media element in the browser cannot send an Authorization header, so there the stream endpoint needs the
    // token in its address. Native playback keeps it in the header.
    url.query_pairs_mut().append_pair("api_key", auth.token.expose());
    url
}
