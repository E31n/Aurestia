//! Turning Subsonic songs and albums into what the library stores.

use au_contracts::ids::UnixMs;
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;

use crate::model::{Album, Artist, ItemGenre, Song};

#[derive(Clone, Debug)]
pub(crate) struct TrackInfo {
    pub(crate) format: AudioFormat,
    pub(crate) size_bytes: Option<u64>,
    pub(crate) suffix: Option<String>,
}

pub(crate) fn track_info(song: &Song) -> TrackInfo {
    let suffix = song
        .suffix
        .as_deref()
        .and_then(|value| non_empty(Some(value)))
        .map(|value| value.to_ascii_lowercase());
    TrackInfo {
        format: audio_format(song),
        size_bytes: song.size,
        suffix,
    }
}

pub(crate) fn map_track(album: Option<&Album>, song: &Song) -> RemoteTrack {
    let album_title = non_empty(song.album.as_deref()).map(str::to_owned).or_else(|| {
        album
            .and_then(|value| non_empty(Some(value.name.as_str())))
            .map(str::to_owned)
    });
    let album_artist = non_empty(song.display_album_artist.as_deref())
        .map(str::to_owned)
        .or_else(|| join_artists(&song.album_artists))
        .or_else(|| {
            album
                .and_then(|value| non_empty(value.display_artist.as_deref()))
                .map(str::to_owned)
        })
        .or_else(|| album.and_then(|value| join_artists(&value.artists)))
        .or_else(|| {
            album
                .and_then(|value| non_empty(value.artist.as_deref()))
                .map(str::to_owned)
        });
    let cover_key = non_empty(song.cover_art.as_deref()).map(str::to_owned).or_else(|| {
        album
            .and_then(|value| non_empty(value.cover_art.as_deref()))
            .map(str::to_owned)
    });
    let recording_mbid = match song.media_type.as_deref().map(str::trim) {
        Some(kind) if !kind.is_empty() && !kind.eq_ignore_ascii_case("song") => None,
        _ => non_empty(song.music_brainz_id.as_deref()).map(str::to_owned),
    };
    let gain = song
        .replay_gain
        .as_ref()
        .map_or_else(ReplayGain::default, |gain| ReplayGain {
            track_db: gain.track_gain,
            track_peak: gain.track_peak,
            album_db: gain.album_gain,
            album_peak: gain.album_peak,
        });
    RemoteTrack {
        item: song.id.clone(),
        title: song.title.clone(),
        artists: song_artists(song, album),
        album: album_title,
        album_artist,
        disc_no: song
            .disc_number
            .and_then(|value| u16::try_from(value).ok())
            .filter(|value| *value > 0),
        track_no: song
            .track
            .and_then(|value| u16::try_from(value).ok())
            .filter(|value| *value > 0),
        year: song
            .year
            .or_else(|| album.and_then(|value| value.year))
            .and_then(|value| u16::try_from(value).ok())
            .filter(|value| *value > 0),
        genres: song_genres(song, album),
        duration_ms: song.duration.unwrap_or(0).saturating_mul(1_000),
        format: audio_format(song),
        size_bytes: song.size,
        path: non_empty(song.path.as_deref()).map(str::to_owned),
        cover_key,
        mbid_recording: recording_mbid,
        mbid_album: album
            .and_then(|value| non_empty(value.music_brainz_id.as_deref()))
            .map(str::to_owned),
        gain,
        liked: Some(non_empty(song.starred.as_deref()).is_some()),
        // Servers omit `userRating` on unrated songs; `None` would keep a stale rating in the store.
        rating: Some(
            song.user_rating
                .map_or(0, |value| u8::try_from(value.clamp(0, 5)).unwrap_or(0)),
        ),
        play_count: song.play_count.map(|value| u32::try_from(value).unwrap_or(u32::MAX)),
        last_played_at: song.played.as_deref().and_then(parse_time),
        added_at: song
            .created
            .as_deref()
            .and_then(parse_time)
            .or_else(|| album.and_then(|value| value.created.as_deref()).and_then(parse_time)),
        modified_at: None,
        compilation: album.and_then(|value| value.is_compilation),
    }
}

pub(crate) fn album_fingerprint(album: &Album) -> String {
    let key = serde_json::json!({
        "id": album.id,
        "name": album.name,
        "version": album.version,
        "artist": album.artist,
        "artistId": album.artist_id,
        "coverArt": album.cover_art,
        "songCount": album.song_count,
        "duration": album.duration,
        "created": album.created,
        "year": album.year,
        "genre": album.genre,
        "musicBrainzId": album.music_brainz_id,
        "isCompilation": album.is_compilation,
        "genres": album.genres.iter().map(|genre| genre.name.as_str()).collect::<Vec<_>>(),
        "artists": album.artists.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>(),
        "displayArtist": album.display_artist,
    });
    serde_json::to_string(&key).unwrap_or_default()
}

fn audio_format(song: &Song) -> AudioFormat {
    AudioFormat {
        codec: codec_of(song.suffix.as_deref(), song.content_type.as_deref()),
        sample_rate_hz: song.sampling_rate,
        bit_depth: song.bit_depth.and_then(|value| u8::try_from(value).ok()),
        channels: song.channel_count.and_then(|value| u8::try_from(value).ok()),
        bitrate_kbps: song.bit_rate,
    }
}

fn codec_of(suffix: Option<&str>, content_type: Option<&str>) -> Codec {
    let suffix = suffix.unwrap_or("").trim().trim_start_matches('.').to_ascii_lowercase();
    let mapped = match suffix.as_str() {
        "flac" => Some(Codec::Flac),
        "alac" => Some(Codec::Alac),
        "wav" | "wave" => Some(Codec::Wav),
        "aiff" | "aif" => Some(Codec::Aiff),
        "mp3" | "mp2" => Some(Codec::Mp3),
        "aac" | "m4a" | "m4b" | "mp4" => Some(Codec::Aac),
        "opus" => Some(Codec::Opus),
        "ogg" | "oga" | "vorbis" => Some(Codec::Vorbis),
        _ => None,
    };
    if let Some(codec) = mapped {
        return codec;
    }
    let content_type = content_type.unwrap_or("").to_ascii_lowercase();
    if content_type.contains("flac") {
        Codec::Flac
    } else if content_type.contains("alac") {
        Codec::Alac
    } else if content_type.contains("wav") {
        Codec::Wav
    } else if content_type.contains("aiff") {
        Codec::Aiff
    } else if content_type.contains("mpeg") || content_type.contains("mp3") {
        Codec::Mp3
    } else if content_type.contains("opus") {
        Codec::Opus
    } else if content_type.contains("vorbis") || content_type.contains("ogg") {
        Codec::Vorbis
    } else if content_type.contains("aac") || content_type.contains("mp4") || content_type.contains("m4a") {
        Codec::Aac
    } else {
        Codec::Other
    }
}

fn song_artists(song: &Song, album: Option<&Album>) -> Vec<String> {
    let names = artist_names(&song.artists);
    if !names.is_empty() {
        return names;
    }
    if let Some(artist) = non_empty(song.artist.as_deref()) {
        return vec![artist.to_owned()];
    }
    if let Some(artist) = non_empty(song.display_artist.as_deref()) {
        return vec![artist.to_owned()];
    }
    if let Some(album) = album {
        let names = artist_names(&album.artists);
        if !names.is_empty() {
            return names;
        }
        if let Some(artist) = non_empty(album.artist.as_deref()) {
            return vec![artist.to_owned()];
        }
    }
    Vec::new()
}

fn artist_names(artists: &[Artist]) -> Vec<String> {
    artists
        .iter()
        .filter_map(|artist| non_empty(Some(artist.name.as_str())).map(str::to_owned))
        .collect()
}

fn join_artists(artists: &[Artist]) -> Option<String> {
    let names = artist_names(artists);
    if names.is_empty() { None } else { Some(names.join(", ")) }
}

fn song_genres(song: &Song, album: Option<&Album>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    extend_genres(&mut out, song.genres.iter());
    if out.is_empty()
        && let Some(genre) = non_empty(song.genre.as_deref())
    {
        push_genre(&mut out, genre);
    }
    if out.is_empty()
        && let Some(album) = album
    {
        extend_genres(&mut out, album.genres.iter());
        if out.is_empty()
            && let Some(genre) = non_empty(album.genre.as_deref())
        {
            push_genre(&mut out, genre);
        }
    }
    out
}

fn extend_genres<'a>(out: &mut Vec<String>, genres: impl Iterator<Item = &'a ItemGenre>) {
    for genre in genres {
        if let Some(name) = non_empty(Some(genre.name.as_str())) {
            push_genre(out, name);
        }
    }
}

fn push_genre(out: &mut Vec<String>, genre: &str) {
    if !out.iter().any(|existing| existing == genre) {
        out.push(genre.to_owned());
    }
}

fn parse_time(text: &str) -> Option<UnixMs> {
    text.trim()
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|time| time.as_millisecond())
}

fn non_empty(value: Option<&str>) -> Option<&str> {
    let trimmed = value?.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}
