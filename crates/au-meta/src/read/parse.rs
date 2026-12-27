//! Turns lofty's parsed tags into a `RemoteTrack` and embedded lyrics.

use au_contracts::lyrics::RawLyrics;
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;
use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use lofty::file::{AudioFile, FileType, TaggedFile, TaggedFileExt};
use lofty::mp4::Mp4Codec;
use lofty::properties::FileProperties;
use lofty::tag::{ItemKey, Tag, TagType};

use super::filename::{FileNameInfo, parse_file_name};
use super::text::{
    clean_text, detect_lyrics_format, lang_code, latin1_bytes, layer_for_description, lrc_language, parse_db,
    parse_flag, parse_number_prefix, parse_peak, parse_r128, parse_year, repair_utf8_mojibake, split_artists,
    split_genres,
};

pub(crate) struct SourceInfo {
    pub size_bytes: Option<u64>,
    pub path: Option<String>,
    pub modified_at: Option<i64>,
}

struct DecodedItem {
    key: ItemKey,
    text: String,
    lang: Option<String>,
    description: String,
}

pub(crate) fn extract(
    tagged: &TaggedFile,
    name: &str,
    file_type: FileType,
    mp4_codec: Option<Mp4Codec>,
    info: SourceInfo,
) -> (RemoteTrack, Vec<RawLyrics>) {
    let decoded = decoded_tags(tagged);
    let FileNameInfo {
        title: file_title,
        artist: file_artist,
        track_no: file_track_no,
    } = parse_file_name(name);

    let title = first_text(&decoded, ItemKey::TrackTitle).unwrap_or(file_title);

    let mut artists = Vec::new();
    for raw in artist_values(&decoded) {
        for name in split_artists(&raw) {
            if !artists
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&name))
            {
                artists.push(name);
            }
        }
    }
    if artists.is_empty()
        && let Some(artist) = file_artist
    {
        artists.push(artist);
    }

    let album = first_text(&decoded, ItemKey::AlbumTitle);
    let album_artist = first_text(&decoded, ItemKey::AlbumArtist)
        .or_else(|| values_in_first_tag(&decoded, ItemKey::AlbumArtists).into_iter().next());
    let disc_no = find_number(&decoded, ItemKey::DiscNumber);
    let track_no = find_number(&decoded, ItemKey::TrackNumber).or(file_track_no);
    let year = find_year(&decoded);
    let genres = split_genres(&values_in_first_tag(&decoded, ItemKey::Genre));
    let properties = tagged.properties();
    // TLEN is in milliseconds. Prefer measured properties when both are present.
    let duration_ms = match u32::try_from(properties.duration().as_millis()).unwrap_or(u32::MAX) {
        0 => find_value(&decoded, ItemKey::Length, |value| {
            value.trim().parse::<u32>().ok().filter(|ms| *ms > 0)
        })
        .unwrap_or(0),
        ms => ms,
    };
    let format = audio_format(file_type, mp4_codec, properties);
    let gain = ReplayGain {
        track_db: find_value(&decoded, ItemKey::ReplayGainTrackGain, parse_db)
            .or_else(|| find_value(&decoded, ItemKey::R128TrackGain, parse_r128)),
        track_peak: find_value(&decoded, ItemKey::ReplayGainTrackPeak, parse_peak),
        album_db: find_value(&decoded, ItemKey::ReplayGainAlbumGain, parse_db)
            .or_else(|| find_value(&decoded, ItemKey::R128AlbumGain, parse_r128)),
        album_peak: find_value(&decoded, ItemKey::ReplayGainAlbumPeak, parse_peak),
    };
    let mbid_recording = first_text(&decoded, ItemKey::MusicBrainzRecordingId);
    let mbid_album = first_text(&decoded, ItemKey::MusicBrainzReleaseId)
        .or_else(|| first_text(&decoded, ItemKey::MusicBrainzReleaseGroupId));
    let compilation = find_value(&decoded, ItemKey::FlagCompilation, parse_flag);
    let embedded_lyrics = read_lyrics(&decoded);

    let track = RemoteTrack {
        item: name.to_string(),
        title,
        artists,
        album,
        album_artist,
        disc_no,
        track_no,
        year,
        genres,
        duration_ms,
        format,
        size_bytes: info.size_bytes,
        path: info.path,
        cover_key: None,
        mbid_recording,
        mbid_album,
        gain,
        liked: None,
        rating: None,
        play_count: None,
        last_played_at: None,
        added_at: None,
        modified_at: info.modified_at,
        compilation,
    };
    (track, embedded_lyrics)
}

fn decoded_tags(tagged: &TaggedFile) -> Vec<Vec<DecodedItem>> {
    let mut tags: Vec<&Tag> = Vec::with_capacity(tagged.tags().len());
    if let Some(primary) = tagged.primary_tag() {
        tags.push(primary);
    }
    for tag in tagged.tags() {
        if !tags.iter().any(|existing| std::ptr::eq(*existing, tag)) {
            tags.push(tag);
        }
    }
    tags.into_iter().map(decode_tag).collect()
}

fn decode_tag(tag: &Tag) -> Vec<DecodedItem> {
    if tag.tag_type() == TagType::Id3v1 {
        return decode_id3v1(tag);
    }
    let mut out = Vec::new();
    for item in tag.items() {
        let Some(raw) = item.value().text() else {
            continue;
        };
        let cleaned = clean_text(raw);
        let repaired = repair_utf8_mojibake(&cleaned);
        let text = clean_text(repaired.as_deref().unwrap_or(cleaned.as_str()));
        if text.is_empty() {
            continue;
        }
        out.push(DecodedItem {
            key: item.key(),
            text,
            lang: lang_code(item.lang()),
            description: clean_text(item.description()),
        });
    }
    out
}

fn decode_id3v1(tag: &Tag) -> Vec<DecodedItem> {
    struct Pending {
        key: ItemKey,
        original: String,
        bytes: Option<Vec<u8>>,
        lang: Option<String>,
        description: String,
    }
    let mut pending = Vec::new();
    for item in tag.items() {
        let Some(raw) = item.value().text() else {
            continue;
        };
        pending.push(Pending {
            key: item.key(),
            original: raw.to_string(),
            bytes: latin1_bytes(raw),
            lang: lang_code(item.lang()),
            description: clean_text(item.description()),
        });
    }
    let mut decoded: Vec<Option<String>> = vec![None; pending.len()];
    let mut pending_indexes = Vec::new();
    let mut combined = Vec::new();
    for (index, item) in pending.iter().enumerate() {
        let Some(bytes) = &item.bytes else {
            continue;
        };
        if let Ok(utf8) = std::str::from_utf8(bytes) {
            decoded[index] = Some(utf8.to_string());
        } else {
            pending_indexes.push(index);
            combined.extend_from_slice(bytes);
            combined.push(b'\n');
        }
    }
    if !pending_indexes.is_empty() {
        let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
        detector.feed(&combined, true);
        let encoding = detector.guess(None, Utf8Detection::Deny);
        for index in pending_indexes {
            let Some(bytes) = &pending[index].bytes else {
                continue;
            };
            let (text, _, had_errors) = encoding.decode(bytes);
            if !had_errors {
                decoded[index] = Some(text.into_owned());
            }
        }
    }
    let mut out = Vec::new();
    for (index, item) in pending.into_iter().enumerate() {
        let raw = decoded[index].take().unwrap_or(item.original);
        let text = clean_text(&raw);
        if text.is_empty() {
            continue;
        }
        out.push(DecodedItem {
            key: item.key,
            text,
            lang: item.lang,
            description: item.description,
        });
    }
    out
}

fn first_text(tags: &[Vec<DecodedItem>], key: ItemKey) -> Option<String> {
    for tag in tags {
        for item in tag {
            if item.key == key && !item.text.is_empty() {
                return Some(item.text.clone());
            }
        }
    }
    None
}

fn values_in_first_tag(tags: &[Vec<DecodedItem>], key: ItemKey) -> Vec<String> {
    for tag in tags {
        let values: Vec<String> = tag
            .iter()
            .filter(|item| item.key == key && !item.text.is_empty())
            .map(|item| item.text.clone())
            .collect();
        if !values.is_empty() {
            return values;
        }
    }
    Vec::new()
}

fn artist_values(tags: &[Vec<DecodedItem>]) -> Vec<String> {
    for tag in tags {
        let mut values: Vec<String> = tag
            .iter()
            .filter(|item| item.key == ItemKey::TrackArtists && !item.text.is_empty())
            .map(|item| item.text.clone())
            .collect();
        if values.is_empty() {
            values = tag
                .iter()
                .filter(|item| item.key == ItemKey::TrackArtist && !item.text.is_empty())
                .map(|item| item.text.clone())
                .collect();
        }
        if !values.is_empty() {
            return values;
        }
    }
    Vec::new()
}

fn find_number(tags: &[Vec<DecodedItem>], key: ItemKey) -> Option<u16> {
    for tag in tags {
        for item in tag {
            if item.key == key
                && let Some(number) = parse_number_prefix(&item.text)
            {
                return Some(number);
            }
        }
    }
    None
}

fn find_year(tags: &[Vec<DecodedItem>]) -> Option<u16> {
    for tag in tags {
        for key in [
            ItemKey::RecordingDate,
            ItemKey::Year,
            ItemKey::ReleaseDate,
            ItemKey::OriginalReleaseDate,
        ] {
            for item in tag {
                if item.key == key
                    && let Some(year) = parse_year(&item.text)
                {
                    return Some(year);
                }
            }
        }
    }
    None
}

fn find_value<T>(tags: &[Vec<DecodedItem>], key: ItemKey, parse: fn(&str) -> Option<T>) -> Option<T> {
    for tag in tags {
        for item in tag {
            if item.key == key
                && let Some(value) = parse(&item.text)
            {
                return Some(value);
            }
        }
    }
    None
}

fn read_lyrics(tags: &[Vec<DecodedItem>]) -> Vec<RawLyrics> {
    let mut lyrics: Vec<RawLyrics> = Vec::new();
    for tag in tags {
        for item in tag {
            if item.key != ItemKey::Lyrics && item.key != ItemKey::UnsyncLyrics {
                continue;
            }
            let body = item.text.trim().to_string();
            if body.is_empty() {
                continue;
            }
            let format = detect_lyrics_format(&body);
            let layer = layer_for_description(&item.description);
            let lang = item.lang.clone().or_else(|| lrc_language(&body));
            let raw = RawLyrics {
                format,
                lang,
                body,
                layer,
            };
            if !lyrics.iter().any(|existing: &RawLyrics| {
                existing.format == raw.format
                    && existing.layer == raw.layer
                    && existing.lang == raw.lang
                    && existing.body == raw.body
            }) {
                lyrics.push(raw);
            }
        }
    }
    lyrics
}

fn audio_format(file_type: FileType, mp4_codec: Option<Mp4Codec>, properties: &FileProperties) -> AudioFormat {
    AudioFormat {
        codec: codec_for(file_type, mp4_codec),
        sample_rate_hz: properties.sample_rate().filter(|value| *value > 0),
        bit_depth: properties.bit_depth().filter(|value| *value > 0),
        channels: properties.channels().filter(|value| *value > 0),
        bitrate_kbps: properties
            .audio_bitrate()
            .or_else(|| properties.overall_bitrate())
            .filter(|value| *value > 0),
    }
}

fn codec_for(file_type: FileType, mp4_codec: Option<Mp4Codec>) -> Codec {
    match file_type {
        FileType::Flac => Codec::Flac,
        FileType::Mpeg => Codec::Mp3,
        FileType::Mp4 => match mp4_codec {
            Some(Mp4Codec::ALAC) => Codec::Alac,
            Some(Mp4Codec::FLAC) => Codec::Flac,
            Some(Mp4Codec::MP3) => Codec::Mp3,
            _ => Codec::Aac,
        },
        FileType::Opus => Codec::Opus,
        FileType::Vorbis => Codec::Vorbis,
        FileType::Wav => Codec::Wav,
        FileType::Aiff => Codec::Aiff,
        FileType::Aac => Codec::Aac,
        _ => Codec::Other,
    }
}
