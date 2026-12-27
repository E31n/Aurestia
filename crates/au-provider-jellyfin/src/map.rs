//! Jellyfin items to the library's tracks.

use std::collections::HashMap;

use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;

use crate::dto::{ItemDto, MediaStream, NameGuidPair};
use crate::time;

pub(crate) fn map_track(item: &ItemDto) -> Option<RemoteTrack> {
    let id = item.id.as_deref().map(str::trim).filter(|id| !id.is_empty())?;
    let id = id.to_owned();
    let source = item.media_sources.as_deref().and_then(|sources| sources.first());
    let artists = clean_names(item.artists.as_deref())
        .or_else(|| names_from_pairs(item.artist_items.as_deref()))
        .or_else(|| names_from_pairs(item.album_artists.as_deref()))
        .or_else(|| nonempty(&item.album_artist).map(|name| vec![name.to_owned()]))
        .unwrap_or_default();
    let album_artist = nonempty(&item.album_artist)
        .map(str::to_owned)
        .or_else(|| names_from_pairs(item.album_artists.as_deref()).map(|names| names.join(", ")));
    let duration_ms = item
        .run_time_ticks
        .into_iter()
        .chain(
            item.media_sources
                .iter()
                .flatten()
                .filter_map(|source| source.run_time_ticks),
        )
        .map(time::ticks_to_ms)
        .find(|ms| *ms > 0)
        .unwrap_or(0);
    let size_bytes = source
        .and_then(|source| source.size)
        .and_then(|size| u64::try_from(size).ok());
    let cover_key = cover_key(item, &id);
    let provider_ids = item.provider_ids.as_ref();
    let gain = ReplayGain {
        track_db: item.normalization_gain.filter(|gain| gain.is_finite()),
        ..ReplayGain::default()
    };
    Some(RemoteTrack {
        item: id,
        title: item.name.clone().unwrap_or_default(),
        artists,
        album: nonempty(&item.album).map(str::to_owned),
        album_artist,
        disc_no: item.parent_index_number.and_then(positive_u16),
        track_no: item.index_number.and_then(positive_u16),
        year: item.production_year.and_then(positive_u16),
        genres: clean_names(item.genres.as_deref()).unwrap_or_default(),
        duration_ms,
        format: format_from_item(item),
        size_bytes,
        path: nonempty(&item.path).map(str::to_owned),
        cover_key,
        mbid_recording: provider_id(provider_ids, "MusicBrainzTrack"),
        mbid_album: provider_id(provider_ids, "MusicBrainzAlbum"),
        gain,
        liked: item.user_data.as_ref().and_then(|user| user.is_favorite),
        rating: None,
        play_count: item
            .user_data
            .as_ref()
            .and_then(|user| user.play_count)
            .and_then(|count| u32::try_from(count).ok()),
        last_played_at: item
            .user_data
            .as_ref()
            .and_then(|user| user.last_played_date.as_deref())
            .and_then(time::timestamp_ms),
        added_at: item.date_created.as_deref().and_then(time::timestamp_ms),
        modified_at: None,
        compilation: None,
    })
}

pub(crate) fn format_from_item(item: &ItemDto) -> AudioFormat {
    let source = item.media_sources.as_deref().and_then(|sources| sources.first());
    let stream = source
        .and_then(|source| source.media_streams.as_deref())
        .and_then(audio_stream);
    let container = item
        .container
        .as_deref()
        .or_else(|| source.and_then(|source| source.container.as_deref()));
    let bitrate_bps = stream
        .and_then(|stream| stream.bit_rate)
        .or_else(|| source.and_then(|source| source.bitrate));
    AudioFormat {
        codec: codec_from_name(stream.and_then(|stream| stream.codec.as_deref()), container),
        sample_rate_hz: stream.and_then(|stream| stream.sample_rate).and_then(positive_u32),
        bit_depth: stream.and_then(|stream| stream.bit_depth).and_then(positive_u8),
        channels: stream.and_then(|stream| stream.channels).and_then(positive_u8),
        bitrate_kbps: bitrate_bps
            .and_then(|bps| u32::try_from(bps).ok())
            .map(|bps| bps / 1000)
            .filter(|kbps| *kbps > 0),
    }
}

fn audio_stream(streams: &[MediaStream]) -> Option<&MediaStream> {
    streams
        .iter()
        .find(|stream| {
            stream
                .stream_type
                .as_deref()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("Audio"))
        })
        .or_else(|| streams.first())
}

fn codec_from_name(codec: Option<&str>, container: Option<&str>) -> Codec {
    let container = container.map(str::trim).unwrap_or_default().to_ascii_lowercase();
    if let Some(codec) = codec.map(str::trim).filter(|value| !value.is_empty()) {
        let lower = codec.to_ascii_lowercase();
        let mapped = match lower.as_str() {
            "flac" => Some(Codec::Flac),
            "alac" => Some(Codec::Alac),
            "mp3" | "mp2" => Some(Codec::Mp3),
            "aac" => Some(Codec::Aac),
            "he-aac" | "he_aac" | "heaac" | "aac_he" | "aac_he_v2" | "he-aacv2" => Some(Codec::HeAac),
            "opus" => Some(Codec::Opus),
            "vorbis" | "ogg" | "oga" => Some(Codec::Vorbis),
            "aiff" | "aif" => Some(Codec::Aiff),
            "wav" | "wave" => Some(Codec::Wav),
            "pcm" | "lpcm" => Some(wav_or_aiff(&container)),
            other if other.starts_with("pcm_") => Some(wav_or_aiff(&container)),
            _ => None,
        };
        if let Some(mapped) = mapped {
            return mapped;
        }
    }
    match container.as_str() {
        "flac" => Codec::Flac,
        "alac" => Codec::Alac,
        "mp3" => Codec::Mp3,
        "aac" => Codec::Aac,
        "opus" => Codec::Opus,
        "ogg" | "oga" | "vorbis" => Codec::Vorbis,
        "wav" | "wave" => Codec::Wav,
        "aiff" | "aif" => Codec::Aiff,
        _ => Codec::Other,
    }
}

fn wav_or_aiff(container: &str) -> Codec {
    if container.contains("aiff") || container.contains("aif") {
        Codec::Aiff
    } else {
        Codec::Wav
    }
}

fn cover_key(item: &ItemDto, id: &str) -> Option<String> {
    let own_image = item.image_tags.as_ref().is_some_and(|tags| {
        tags.iter()
            .any(|(kind, tag)| kind.eq_ignore_ascii_case("Primary") && !tag.trim().is_empty())
    });
    if own_image {
        return Some(id.to_owned());
    }
    let album_id = nonempty(&item.album_id)?;
    nonempty(&item.album_primary_image_tag)?;
    Some(album_id.to_owned())
}

fn provider_id(ids: Option<&HashMap<String, Option<String>>>, name: &str) -> Option<String> {
    for (key, value) in ids? {
        if !key.eq_ignore_ascii_case(name) {
            continue;
        }
        if let Some(value) = value {
            let value = value.trim();
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

fn clean_names(names: Option<&[String]>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for name in names? {
        let name = name.trim();
        if !name.is_empty() {
            out.push(name.to_owned());
        }
    }
    (!out.is_empty()).then_some(out)
}

fn names_from_pairs(pairs: Option<&[NameGuidPair]>) -> Option<Vec<String>> {
    let mut out = Vec::new();
    for pair in pairs? {
        if let Some(name) = pair.name.as_deref().map(str::trim).filter(|name| !name.is_empty()) {
            out.push(name.to_owned());
        }
    }
    (!out.is_empty()).then_some(out)
}

fn nonempty(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|value| !value.is_empty())
}

fn positive_u32(value: i32) -> Option<u32> {
    u32::try_from(value).ok().filter(|value| *value > 0)
}

fn positive_u16(value: i32) -> Option<u16> {
    u16::try_from(value).ok().filter(|value| *value > 0)
}

fn positive_u8(value: i32) -> Option<u8> {
    u8::try_from(value).ok().filter(|value| *value > 0)
}
