//! Choosing the stream address: original, capped, transcoded, and seeking it.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::platform::Private;
use au_contracts::provider::{StreamRequest, StreamSource};

use crate::SubsonicProvider;
use crate::mapping::{TrackInfo, track_info};
use crate::model::{Song, TranscodeDecision};
use crate::reply::parse_reply;

const DECISION_TTL_MS: UnixMs = 48 * 60 * 60 * 1_000;

pub(crate) async fn resolve(
    provider: &SubsonicProvider,
    item: &str,
    request: &StreamRequest,
) -> Result<StreamSource, CoreError> {
    if item.trim().is_empty() {
        return Err(CoreError::new(ErrorCode::NotFound, "unknown item").from_source(provider.id));
    }
    provider.ensure_extensions().await;
    let info = match provider.cached_track(item) {
        Some(info) => info,
        None => provider.get_song(item).await?,
    };
    let Some(max_kbps) = request.max_kbps.filter(|kbps| *kbps > 0) else {
        return original(provider, item, &info);
    };
    let (target_codec, target_format) = choose_target(&request.accept);
    let (extensions, _) = provider.extensions_snapshot();
    if extensions.transcoding {
        let decision = transcode_decision(provider, item, max_kbps, &info, target_codec).await?;
        if decision.can_direct_play {
            return original(provider, item, &info);
        }
        if !decision.can_transcode {
            return Err(CoreError::new(
                ErrorCode::MediaUnplayable,
                "the server cannot play this song in a supported format",
            )
            .from_source(provider.id));
        }
        let (codec, format) = decision_target(&decision, target_codec, target_format);
        let bitrate_kbps = decision
            .transcode_stream
            .as_ref()
            .and_then(|stream| stream.audio_bitrate)
            .map(|bps| bps / 1_000)
            .filter(|kbps| *kbps > 0)
            .unwrap_or(max_kbps);
        let url = capped_url(
            provider,
            item,
            max_kbps,
            &format,
            request.start_ms,
            extensions.transcode_offset,
        )?;
        let expires_at = Some(provider.rt.unix_ms().saturating_add(DECISION_TTL_MS));
        return Ok(http_source(
            url,
            format_audio(codec, bitrate_kbps),
            false,
            None,
            expires_at,
        ));
    }
    let url = capped_url(
        provider,
        item,
        max_kbps,
        target_format,
        request.start_ms,
        extensions.transcode_offset,
    )?;
    Ok(http_source(
        url,
        format_audio(target_codec, max_kbps),
        false,
        None,
        None,
    ))
}

fn original(provider: &SubsonicProvider, item: &str, info: &TrackInfo) -> Result<StreamSource, CoreError> {
    let url = provider.stream_url("stream", &[("id", item)])?;
    Ok(http_source(url, info.format, true, info.size_bytes, None))
}

fn capped_url(
    provider: &SubsonicProvider,
    item: &str,
    max_kbps: u32,
    format: &str,
    start_ms: u32,
    transcode_offset: bool,
) -> Result<url::Url, CoreError> {
    let bitrate = max_kbps.to_string();
    let offset = (start_ms / 1_000).to_string();
    let mut extra: Vec<(&str, &str)> = vec![("id", item), ("format", format), ("maxBitRate", bitrate.as_str())];
    if transcode_offset && start_ms >= 1_000 {
        extra.push(("timeOffset", offset.as_str()));
    }
    provider.stream_url("stream", &extra)
}

fn http_source(
    url: url::Url,
    format: AudioFormat,
    supports_range: bool,
    content_length: Option<u64>,
    expires_at: Option<UnixMs>,
) -> StreamSource {
    StreamSource::Http {
        url: Private::new(url.to_string()),
        headers: Vec::new(),
        supports_range,
        content_length,
        expires_at,
        format,
    }
}

fn format_audio(codec: Codec, bitrate_kbps: u32) -> AudioFormat {
    AudioFormat {
        codec,
        sample_rate_hz: None,
        bit_depth: None,
        channels: None,
        bitrate_kbps: Some(bitrate_kbps),
    }
}

fn choose_target(accept: &[Codec]) -> (Codec, &'static str) {
    if accept.is_empty() || accept.iter().any(|codec| *codec == Codec::Opus) {
        return (Codec::Opus, "opus");
    }
    for codec in accept {
        match codec {
            Codec::Mp3 => return (Codec::Mp3, "mp3"),
            Codec::Aac | Codec::HeAac => return (Codec::Aac, "aac"),
            Codec::Vorbis => return (Codec::Vorbis, "ogg"),
            _ => {}
        }
    }
    (Codec::Opus, "opus")
}

fn parse_codec_name(value: &str) -> Option<(Codec, &'static str)> {
    match value.trim().to_ascii_lowercase().as_str() {
        "opus" => Some((Codec::Opus, "opus")),
        "mp3" | "mpeg" => Some((Codec::Mp3, "mp3")),
        "aac" | "he-aac" | "heaac" => Some((Codec::Aac, "aac")),
        "flac" => Some((Codec::Flac, "flac")),
        "vorbis" | "ogg" | "oga" => Some((Codec::Vorbis, "ogg")),
        "alac" => Some((Codec::Alac, "alac")),
        "wav" | "wave" => Some((Codec::Wav, "wav")),
        "aiff" | "aif" => Some((Codec::Aiff, "aiff")),
        _ => None,
    }
}

fn decision_target(decision: &TranscodeDecision, fallback_codec: Codec, fallback_format: &str) -> (Codec, String) {
    if let Some(stream) = &decision.transcode_stream {
        for candidate in [stream.codec.as_deref(), stream.container.as_deref()]
            .into_iter()
            .flatten()
        {
            if let Some((codec, format)) = parse_codec_name(candidate) {
                return (codec, format.to_owned());
            }
        }
    }
    (fallback_codec, fallback_format.to_owned())
}

fn codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::Flac => "flac",
        Codec::Alac => "alac",
        Codec::Wav => "wav",
        Codec::Aiff => "aiff",
        Codec::Mp3 => "mp3",
        Codec::Aac | Codec::HeAac => "aac",
        Codec::Opus => "opus",
        Codec::Vorbis => "vorbis",
        _ => "",
    }
}

fn source_container(info: &TrackInfo) -> String {
    if let Some(suffix) = &info.suffix {
        return suffix.clone();
    }
    match info.format.codec {
        Codec::Alac | Codec::Aac | Codec::HeAac => "m4a".to_owned(),
        Codec::Opus | Codec::Vorbis => "ogg".to_owned(),
        other => codec_name(other).to_owned(),
    }
}

fn target_container(codec: Codec) -> String {
    match codec {
        Codec::Alac | Codec::Aac | Codec::HeAac => "mp4".to_owned(),
        Codec::Opus | Codec::Vorbis => "ogg".to_owned(),
        other => codec_name(other).to_owned(),
    }
}

fn client_info_json(max_kbps: u32, info: &TrackInfo, target_codec: Codec) -> Result<String, CoreError> {
    let bitrate = max_kbps.saturating_mul(1_000);
    let platform = if cfg!(target_family = "wasm") { "Web" } else { "Desktop" };
    let client_info = serde_json::json!({
        "name": "Aurestia",
        "platform": platform,
        "maxAudioBitrate": bitrate,
        "maxTranscodingAudioBitrate": bitrate,
        "directPlayProfiles": [{
            "containers": [source_container(info)],
            "audioCodecs": [codec_name(info.format.codec)],
            "protocols": ["http"],
        }],
        "transcodingProfiles": [{
            "container": target_container(target_codec),
            "audioCodec": codec_name(target_codec),
            "protocol": "http",
        }],
    });
    serde_json::to_string(&client_info)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "cannot write the transcode request"))
}

async fn transcode_decision(
    provider: &SubsonicProvider,
    item: &str,
    max_kbps: u32,
    info: &TrackInfo,
    target_codec: Codec,
) -> Result<TranscodeDecision, CoreError> {
    let body = client_info_json(max_kbps, info, target_codec).map_err(|error| error.from_source(provider.id))?;
    let response = provider
        .post_json(
            "getTranscodeDecision",
            &[("mediaId", item), ("mediaType", "song")],
            &body,
        )
        .await?;
    let reply = parse_reply(&response, provider.id)?;
    Ok(reply.transcode_decision.unwrap_or_default())
}

impl SubsonicProvider {
    async fn get_song(&self, item: &str) -> Result<TrackInfo, CoreError> {
        let reply = self.api_json("getSong", &[("id", item)]).await?;
        let song: Song = reply
            .song
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "unknown item").from_source(self.id))?;
        self.remember_song(&song);
        Ok(track_info(&song))
    }
}
