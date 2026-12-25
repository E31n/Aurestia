//! The lofty tag built from a `RemoteTrack` and its lyrics.

use au_contracts::lyrics::{LyricsFormat, LyricsLayer, RawLyrics};
use au_contracts::provider::RemoteTrack;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};

pub(super) fn build(tag_type: TagType, track: &RemoteTrack, cover: Option<&[u8]>, lyrics: &[RawLyrics]) -> Tag {
    let mut tag = Tag::new(tag_type);

    insert_text(&mut tag, ItemKey::TrackTitle, &track.title);

    let artists: Vec<&str> = track
        .artists
        .iter()
        .map(String::as_str)
        .filter(|name| !name.is_empty())
        .collect();
    for artist in &artists {
        let _ = tag.push(TagItem::new(
            ItemKey::TrackArtists,
            ItemValue::Text((*artist).to_string()),
        ));
    }
    if !artists.is_empty() {
        if tag_type == TagType::VorbisComments {
            for artist in &artists {
                let _ = tag.push(TagItem::new(
                    ItemKey::TrackArtist,
                    ItemValue::Text((*artist).to_string()),
                ));
            }
        } else {
            insert_text(&mut tag, ItemKey::TrackArtist, &artists.join(" / "));
        }
    }

    if let Some(album) = track.album.as_deref() {
        insert_text(&mut tag, ItemKey::AlbumTitle, album);
    }
    if let Some(album_artist) = track.album_artist.as_deref() {
        insert_text(&mut tag, ItemKey::AlbumArtist, album_artist);
    }
    if let Some(disc_no) = track.disc_no {
        insert_text(&mut tag, ItemKey::DiscNumber, &disc_no.to_string());
    }
    if let Some(track_no) = track.track_no {
        insert_text(&mut tag, ItemKey::TrackNumber, &track_no.to_string());
    }
    if let Some(year) = track.year {
        insert_text(&mut tag, ItemKey::RecordingDate, &year.to_string());
    }
    for genre in &track.genres {
        if !genre.is_empty() {
            let _ = tag.push(TagItem::new(ItemKey::Genre, ItemValue::Text(genre.clone())));
        }
    }
    if let Some(value) = track.mbid_recording.as_deref() {
        insert_text(&mut tag, ItemKey::MusicBrainzRecordingId, value);
    }
    if let Some(value) = track.mbid_album.as_deref() {
        insert_text(&mut tag, ItemKey::MusicBrainzReleaseId, value);
    }
    if let Some(value) = track.gain.track_db.filter(|value| value.is_finite()) {
        insert_text(&mut tag, ItemKey::ReplayGainTrackGain, &format!("{value} dB"));
    }
    if let Some(value) = track.gain.track_peak.filter(|value| value.is_finite() && *value >= 0.0) {
        insert_text(&mut tag, ItemKey::ReplayGainTrackPeak, &value.to_string());
    }
    if let Some(value) = track.gain.album_db.filter(|value| value.is_finite()) {
        insert_text(&mut tag, ItemKey::ReplayGainAlbumGain, &format!("{value} dB"));
    }
    if let Some(value) = track.gain.album_peak.filter(|value| value.is_finite() && *value >= 0.0) {
        insert_text(&mut tag, ItemKey::ReplayGainAlbumPeak, &value.to_string());
    }
    if let Some(compilation) = track.compilation {
        insert_text(
            &mut tag,
            ItemKey::FlagCompilation,
            if compilation { "1" } else { "0" },
        );
    }
    if let Some(jpeg) = cover {
        tag.push_picture(
            Picture::unchecked(jpeg.to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Jpeg)
                .build(),
        );
    }
    add_lyrics(&mut tag, tag_type, lyrics);
    tag
}

/// The TTML body that goes next to the file instead of into its tags.
pub(super) fn ttml_sidecar(lyrics: &[RawLyrics]) -> Option<&str> {
    let mut fallback: Option<&str> = None;
    for entry in lyrics {
        if entry.format != LyricsFormat::Ttml || entry.body.trim().is_empty() {
            continue;
        }
        if entry.layer == LyricsLayer::Main {
            return Some(entry.body.as_str());
        }
        if fallback.is_none() {
            fallback = Some(entry.body.as_str());
        }
    }
    fallback
}

fn insert_text(tag: &mut Tag, key: ItemKey, value: &str) {
    if !value.is_empty() {
        let _ = tag.insert_text(key, value.to_string());
    }
}

fn add_lyrics(tag: &mut Tag, tag_type: TagType, lyrics: &[RawLyrics]) {
    for entry in lyrics {
        let body = entry.body.trim();
        if body.is_empty() {
            continue;
        }
        let key = if entry.format == LyricsFormat::Plain {
            ItemKey::UnsyncLyrics
        } else if matches!(entry.format, LyricsFormat::Lrc | LyricsFormat::EnhancedLrc) {
            if tag_type == TagType::Id3v2 {
                ItemKey::UnsyncLyrics
            } else {
                ItemKey::Lyrics
            }
        } else {
            continue;
        };
        let mut item = TagItem::new(key, ItemValue::Text(body.to_string()));
        item.set_lang(lang_bytes(entry.lang.as_deref()));
        let description = layer_description(entry.layer);
        if !description.is_empty() {
            item.set_description(description.to_string());
        }
        let _ = tag.push(item);
    }
}

fn lang_bytes(lang: Option<&str>) -> [u8; 3] {
    let Some(lang) = lang.map(str::trim).filter(|value| !value.is_empty()) else {
        return *b"XXX";
    };
    let bytes = lang.as_bytes();
    if bytes.len() == 3 && bytes.iter().all(|byte| byte.is_ascii_alphabetic()) {
        let mut out = [0u8; 3];
        for (slot, byte) in out.iter_mut().zip(bytes) {
            *slot = byte.to_ascii_lowercase();
        }
        out
    } else {
        *b"XXX"
    }
}

fn layer_description(layer: LyricsLayer) -> &'static str {
    match layer {
        LyricsLayer::Main => "",
        LyricsLayer::Translation => "translation",
        LyricsLayer::Reading => "reading",
        _ => "",
    }
}
