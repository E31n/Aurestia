//! Reading tags, covers and sidecar lyrics out of real files.
#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use au_contracts::lyrics::{LyricsFormat, LyricsLayer};
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;
use au_meta::cover::{CoverImage, read_cover};
use au_meta::read::{mark_compilations, read, read_file};
use au_meta::sidecar::find_sidecars;
use au_testkit::audio_files::{fixture, sine, wav};
use lofty::config::WriteOptions;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::tag::{ItemKey, ItemValue, Tag, TagItem, TagType};

/// A valid 1x1 PNG, small enough to embed in the test binary.
const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00,
    0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00,
    0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0x00, 0x05,
    0x00, 0x01, 0xff, 0x89, 0x99, 0x3d, 0x1d, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42,
    0x60, 0x82,
];

const SHIFT_JIS_TITLE: &[u8] = &[0x96, 0xE9, 0x82, 0xC9, 0x8B, 0x70, 0x82, 0xAF, 0x82, 0xE9];
const SHIFT_JIS_ARTIST: &[u8] = &[0x83, 0x88, 0x83, 0x8B, 0x83, 0x56, 0x83, 0x4A];
const SHIFT_JIS_ALBUM: &[u8] = &[
    0x82, 0xBE, 0x82, 0xA9, 0x82, 0xE7, 0x96, 0x6C, 0x82, 0xCD, 0x89, 0xB9, 0x8A, 0x79, 0x82, 0xF0, 0x8E,
    0xAB, 0x82, 0xDF, 0x82, 0xBD,
];
const CP1251_TITLE: &[u8] = &[
    0xC3, 0xF0, 0xF3, 0xEF, 0xEF, 0xE0, 0x20, 0xEA, 0xF0, 0xEE, 0xE2, 0xE8,
];
const CP1251_ARTIST: &[u8] = &[0xCA, 0xE8, 0xED, 0xEE];
const CP1251_ALBUM: &[u8] = &[
    0xC7, 0xE2, 0xE5, 0xE7, 0xE4, 0xE0, 0x20, 0xEF, 0xEE, 0x20, 0xE8, 0xEC, 0xE5, 0xED, 0xE8, 0x20, 0xD1,
    0xEE, 0xEB, 0xED, 0xF6, 0xE5,
];

fn tag_type_for(ext: &str) -> TagType {
    match ext {
        "flac" | "opus" | "ogg" => TagType::VorbisComments,
        "m4a" => TagType::Mp4Ilst,
        _ => TagType::Id3v2,
    }
}

fn save_tags(path: &Path, tag: Tag) {
    let mut file = lofty::read_from_path(path).unwrap();
    let _ = file.insert_tag(tag);
    file.save_to_path(path, WriteOptions::default()).unwrap();
}

fn add_common_tags(tag: &mut Tag) {
    let _ = tag.insert_text(ItemKey::TrackTitle, "Test Title".into());
    let _ = tag.insert_text(ItemKey::TrackArtists, "Artist One / Artist Two".into());
    let _ = tag.insert_text(ItemKey::AlbumTitle, "Test Album".into());
    let _ = tag.insert_text(ItemKey::TrackNumber, "3".into());
    let _ = tag.insert_text(ItemKey::TrackTotal, "12".into());
    let _ = tag.insert_text(ItemKey::DiscNumber, "1".into());
    let _ = tag.insert_text(ItemKey::DiscTotal, "2".into());
    let _ = tag.insert_text(ItemKey::RecordingDate, "2004-05-17".into());
    let _ = tag.insert_text(ItemKey::Genre, "Electronic".into());
}

fn assert_read_all(path: &Path, ext: &str) {
    let meta = read_file(path).unwrap();
    let track = meta.track;
    assert_eq!(track.title, "Test Title", "{ext}");
    assert_eq!(
        track.artists,
        vec!["Artist One".to_string(), "Artist Two".to_string()],
        "{ext}"
    );
    assert_eq!(track.album.as_deref(), Some("Test Album"), "{ext}");
    assert_eq!(track.track_no, Some(3), "{ext}");
    assert_eq!(track.disc_no, Some(1), "{ext}");
    assert_eq!(track.year, Some(2004), "{ext}");
    assert_eq!(track.genres, vec!["Electronic".to_string()], "{ext}");
    let duration_ms = track.duration_ms;
    assert!(
        (1400..=1600).contains(&duration_ms),
        "{ext}: duration {duration_ms}"
    );
    assert_eq!(track.format.sample_rate_hz, Some(48_000), "{ext}");
    assert_eq!(track.format.channels, Some(1), "{ext}");
    let codec = match ext {
        "flac" => Codec::Flac,
        "mp3" => Codec::Mp3,
        "m4a" => Codec::Aac,
        "opus" => Codec::Opus,
        "ogg" => Codec::Vorbis,
        "wav" => Codec::Wav,
        "aiff" => Codec::Aiff,
        other => panic!("unexpected extension {other}"),
    };
    assert_eq!(track.format.codec, codec, "{ext}");
    if matches!(codec, Codec::Flac | Codec::Wav | Codec::Aiff) {
        assert_eq!(track.format.bit_depth, Some(16), "{ext}");
    }
    assert!(track.format.bitrate_kbps.is_some(), "{ext}");
    assert!(!meta.embedded_cover, "{ext}");
}

fn aiff_bytes(samples: &[f32], rate: u32) -> Vec<u8> {
    let frames = u32::try_from(samples.len()).unwrap();
    let mut comm = Vec::new();
    comm.extend(1u16.to_be_bytes());
    comm.extend(frames.to_be_bytes());
    comm.extend(16u16.to_be_bytes());
    comm.extend(extended80(rate));
    let mut ssnd = Vec::new();
    ssnd.extend(0u32.to_be_bytes());
    ssnd.extend(0u32.to_be_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        ssnd.extend(value.to_be_bytes());
    }
    let mut body = Vec::new();
    body.extend(b"AIFF");
    body.extend(b"COMM");
    body.extend(u32::try_from(comm.len()).unwrap().to_be_bytes());
    body.extend(&comm);
    body.extend(b"SSND");
    body.extend(u32::try_from(ssnd.len()).unwrap().to_be_bytes());
    body.extend(&ssnd);
    let mut file = Vec::new();
    file.extend(b"FORM");
    file.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
    file.extend(body);
    file
}

fn extended80(value: u32) -> [u8; 10] {
    if value == 0 {
        return [0; 10];
    }
    let exponent = 31 - value.leading_zeros();
    let biased = u16::try_from(exponent + 16_383).unwrap();
    let mantissa = u64::from(value) << (63 - exponent);
    let mut out = [0u8; 10];
    out[..2].copy_from_slice(&biased.to_be_bytes());
    out[2..].copy_from_slice(&mantissa.to_be_bytes());
    out
}

#[test]
fn reads_all_formats() {
    let dir = tempfile::tempdir().unwrap();
    let samples = sine(440.0, 1.5, 48_000);
    for (ext, source) in [
        ("flac", "sine-1.flac"),
        ("mp3", "sine-1.mp3"),
        ("m4a", "sine-1.m4a"),
        ("opus", "sine-1.opus"),
        ("ogg", "sine-1.ogg"),
    ] {
        let path = dir.path().join(format!("song.{ext}"));
        fs::copy(fixture(source), &path).unwrap();
        let mut tag = Tag::new(tag_type_for(ext));
        add_common_tags(&mut tag);
        save_tags(&path, tag);
        assert_read_all(&path, ext);
    }
    let wav_path: PathBuf = dir.path().join("song.wav");
    fs::write(&wav_path, wav(&samples, 48_000, 1)).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    add_common_tags(&mut tag);
    save_tags(&wav_path, tag);
    assert_read_all(&wav_path, "wav");

    let aiff_path = dir.path().join("song.aiff");
    fs::write(&aiff_path, aiff_bytes(&samples, 48_000)).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    add_common_tags(&mut tag);
    save_tags(&aiff_path, tag);
    assert_read_all(&aiff_path, "aiff");

    let hires_path = dir.path().join("hires.flac");
    fs::copy(fixture("hires.flac"), &hires_path).unwrap();
    let meta = read_file(&hires_path).unwrap();
    assert_eq!(meta.track.title, "hires");
    assert_eq!(meta.track.format.codec, Codec::Flac);
    assert_eq!(meta.track.format.sample_rate_hz, Some(96_000));
    assert_eq!(meta.track.format.bit_depth, Some(24));
    assert_eq!(meta.track.format.channels, Some(1));
    assert!((480..=520).contains(&meta.track.duration_ms));
}

#[test]
fn broken_tags_fall_back_to_filename() {
    let dir = tempfile::tempdir().unwrap();
    let named = dir.path().join("03 - Artist - Title.mp3");
    fs::copy(fixture("sine-1.mp3"), &named).unwrap();
    let meta = read_file(&named).unwrap();
    assert_eq!(meta.track.track_no, Some(3));
    assert_eq!(meta.track.artists, vec!["Artist".to_string()]);
    assert_eq!(meta.track.title, "Title");

    let noise = dir.path().join("noise.mp3");
    fs::copy(fixture("sine-1.mp3"), &noise).unwrap();
    let meta = read_file(&noise).unwrap();
    assert_eq!(meta.track.title, "noise");
    assert_eq!(meta.track.track_no, None);
    assert!(meta.track.artists.is_empty());
}

#[test]
fn old_encodings() {
    let dir = tempfile::tempdir().unwrap();

    let sjis = dir.path().join("sjis.mp3");
    fs::copy(fixture("sine-1.mp3"), &sjis).unwrap();
    append_id3v1(&sjis, SHIFT_JIS_TITLE, SHIFT_JIS_ARTIST, SHIFT_JIS_ALBUM, b"2004", 7, 17);
    let meta = read_file(&sjis).unwrap();
    assert_eq!(meta.track.title, "夜に駆ける");
    assert_eq!(meta.track.artists, vec!["ヨルシカ".to_string()]);
    assert_eq!(meta.track.album.as_deref(), Some("だから僕は音楽を辞めた"));
    assert_eq!(meta.track.year, Some(2004));
    assert_eq!(meta.track.track_no, Some(7));
    assert_eq!(meta.track.genres, vec!["Rock".to_string()]);

    let cp1251 = dir.path().join("cp1251.mp3");
    fs::copy(fixture("sine-1.mp3"), &cp1251).unwrap();
    append_id3v1(&cp1251, CP1251_TITLE, CP1251_ARTIST, CP1251_ALBUM, b"1999", 4, 13);
    let meta = read_file(&cp1251).unwrap();
    assert_eq!(meta.track.title, "Группа крови");
    assert_eq!(meta.track.artists, vec!["Кино".to_string()]);
    assert_eq!(meta.track.album.as_deref(), Some("Звезда по имени Солнце"));
    assert_eq!(meta.track.year, Some(1999));
    assert_eq!(meta.track.track_no, Some(4));
    assert_eq!(meta.track.genres, vec!["Pop".to_string()]);
}

fn append_id3v1(path: &Path, title: &[u8], artist: &[u8], album: &[u8], year: &[u8], track: u8, genre: u8) {
    let mut tag = [0u8; 128];
    tag[..3].copy_from_slice(b"TAG");
    put_field(&mut tag[3..33], title);
    put_field(&mut tag[33..63], artist);
    put_field(&mut tag[63..93], album);
    put_field(&mut tag[93..97], year);
    tag[125] = 0;
    tag[126] = track;
    tag[127] = genre;
    let mut file = fs::OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(&tag).unwrap();
}

fn put_field(slot: &mut [u8], value: &[u8]) {
    let len = value.len().min(slot.len());
    slot[..len].copy_from_slice(&value[..len]);
}

#[test]
fn several_artists() {
    let dir = tempfile::tempdir().unwrap();
    let cases: [(&str, Vec<(ItemKey, &str)>); 6] = [
        ("artists", vec![(ItemKey::TrackArtists, "A; B")]),
        ("semicolon", vec![(ItemKey::TrackArtist, "A; B")]),
        ("slash", vec![(ItemKey::TrackArtist, "A / B")]),
        (
            "repeated",
            vec![(ItemKey::TrackArtist, "A"), (ItemKey::TrackArtist, "B")],
        ),
        ("acdc", vec![(ItemKey::TrackArtist, "AC/DC")]),
        ("comma", vec![(ItemKey::TrackArtist, "Earth, Wind & Fire")]),
    ];
    for (index, (label, fields)) in cases.into_iter().enumerate() {
        let path = dir.path().join(format!("case-{index}.flac"));
        fs::copy(fixture("sine-1.flac"), &path).unwrap();
        let mut tag = Tag::new(TagType::VorbisComments);
        for (key, value) in &fields {
            if *key == ItemKey::TrackArtists {
                let _ = tag.insert_text(*key, (*value).to_string());
            } else {
                assert!(tag.push(TagItem::new(*key, ItemValue::Text((*value).to_string()))));
            }
        }
        save_tags(&path, tag);
        let meta = read_file(&path).unwrap();
        let expected = match label {
            "acdc" => vec!["AC/DC".to_string()],
            "comma" => vec!["Earth, Wind & Fire".to_string()],
            _ => vec!["A".to_string(), "B".to_string()],
        };
        assert_eq!(meta.track.artists, expected, "{label}");
    }

    let artists_mp3 = dir.path().join("artists.mp3");
    fs::copy(fixture("sine-1.mp3"), &artists_mp3).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    let _ = tag.insert_text(ItemKey::TrackArtists, "A / B".into());
    save_tags(&artists_mp3, tag);
    assert_eq!(
        read_file(&artists_mp3).unwrap().track.artists,
        vec!["A".to_string(), "B".to_string()]
    );

    let repeated_mp3 = dir.path().join("repeated.mp3");
    fs::copy(fixture("sine-1.mp3"), &repeated_mp3).unwrap();
    let mut tag = Tag::new(TagType::Id3v2);
    assert!(tag.push(TagItem::new(
        ItemKey::TrackArtist,
        ItemValue::Text("A".into())
    )));
    assert!(tag.push(TagItem::new(
        ItemKey::TrackArtist,
        ItemValue::Text("B".into())
    )));
    save_tags(&repeated_mp3, tag);
    assert_eq!(
        read_file(&repeated_mp3).unwrap().track.artists,
        vec!["A".to_string(), "B".to_string()]
    );
}

#[test]
fn replaygain_and_r128() {
    let dir = tempfile::tempdir().unwrap();
    let flac = dir.path().join("gain.flac");
    fs::copy(fixture("sine-1.flac"), &flac).unwrap();
    let mut tag = Tag::new(TagType::VorbisComments);
    let _ = tag.insert_text(ItemKey::ReplayGainTrackGain, " -6.50 dB ".into());
    let _ = tag.insert_text(ItemKey::ReplayGainTrackPeak, "0.987".into());
    let _ = tag.insert_text(ItemKey::ReplayGainAlbumGain, "-7.25 dB".into());
    let _ = tag.insert_text(ItemKey::ReplayGainAlbumPeak, "1.012".into());
    save_tags(&flac, tag);
    let text = read_file(&flac).unwrap().track.gain;

    let opus = dir.path().join("gain.opus");
    fs::copy(fixture("sine-1.opus"), &opus).unwrap();
    let mut tag = Tag::new(TagType::VorbisComments);
    let _ = tag.insert_text(ItemKey::R128TrackGain, "-2944".into());
    let _ = tag.insert_text(ItemKey::R128AlbumGain, "-3136".into());
    save_tags(&opus, tag);
    let r128 = read_file(&opus).unwrap().track.gain;

    assert!((text.track_db.unwrap() - (-6.5)).abs() < 1e-4);
    assert!((text.track_peak.unwrap() - 0.987).abs() < 1e-4);
    assert!((text.album_db.unwrap() - (-7.25)).abs() < 1e-4);
    assert!((text.album_peak.unwrap() - 1.012).abs() < 1e-4);
    assert!((r128.track_db.unwrap() - (-6.5)).abs() < 1e-4);
    assert!((r128.album_db.unwrap() - (-7.25)).abs() < 1e-4);
    assert_eq!(r128.track_peak, None);
    assert_eq!(r128.album_peak, None);
    assert!((text.track_db.unwrap() - r128.track_db.unwrap()).abs() < 1e-4);
    assert!((text.album_db.unwrap() - r128.album_db.unwrap()).abs() < 1e-4);
    assert_eq!(ReplayGain::default().track_db, None);
}

fn remote_track(
    artist: &str,
    album: &str,
    album_artist: Option<&str>,
    compilation: Option<bool>,
) -> RemoteTrack {
    RemoteTrack {
        item: String::new(),
        title: "Track".into(),
        artists: vec![artist.into()],
        album: Some(album.into()),
        album_artist: album_artist.map(|value| value.to_string()),
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: 1000,
        format: AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: None,
            bit_depth: None,
            channels: None,
            bitrate_kbps: None,
        },
        size_bytes: None,
        path: None,
        cover_key: None,
        mbid_recording: None,
        mbid_album: None,
        gain: ReplayGain::default(),
        liked: None,
        rating: None,
        play_count: None,
        last_played_at: None,
        added_at: None,
        modified_at: None,
        compilation,
    }
}

#[test]
fn compilation_detection() {
    let mut folder = vec![
        remote_track("Alpha", "Mixed", None, None),
        remote_track("Beta", "Mixed", None, None),
        remote_track("Gamma", "Mixed", None, None),
        remote_track("Alpha", "Duo", None, None),
        remote_track("Beta", "Duo", None, None),
        remote_track("Alpha", "Tagged False", None, Some(false)),
        remote_track("Beta", "Tagged False", None, None),
        remote_track("Gamma", "Tagged False", None, None),
        remote_track("Solo", "Tagged True", Some("Solo"), Some(true)),
        remote_track("Solo", "Tagged True", Some("Solo"), None),
        remote_track("One", "With Album Artist", Some("Curator"), None),
        remote_track("Two", "With Album Artist", Some("Curator"), None),
        remote_track("Three", "With Album Artist", Some("Curator"), None),
    ];
    mark_compilations(&mut folder);
    for track in &folder[..3] {
        let album = track.album.as_deref().unwrap_or("");
        assert_eq!(track.compilation, Some(true), "{album}");
    }
    for track in &folder[3..5] {
        assert_eq!(track.compilation, Some(false));
    }
    for track in &folder[5..8] {
        assert_eq!(track.compilation, Some(false));
    }
    for track in &folder[8..10] {
        assert_eq!(track.compilation, Some(true));
    }
    for track in &folder[10..13] {
        assert_eq!(track.compilation, Some(false));
    }
}

#[test]
fn corrupt_file_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    for source in ["sine-1.flac", "sine-1.mp3", "sine-1.m4a", "sine-1.opus", "sine-1.ogg"] {
        let bytes = fs::read(fixture(source)).unwrap();
        for len in [0usize, 1, 10, 40, 64] {
            let cut = &bytes[..len.min(bytes.len())];
            let mut cursor = Cursor::new(cut.to_vec());
            assert!(read(&mut cursor, source).is_err(), "{source} cut to {len}");
            let path = dir.path().join(format!("cut-{len}-{source}"));
            fs::write(&path, cut).unwrap();
            assert!(read_file(&path).is_err(), "{source} cut to {len} on disk");
        }
    }

    let extensions = ["mp3", "flac", "opus", "ogg", "m4a", "wav", "aiff", "bin"];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for case in 0..200usize {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        let len = (state as usize) % 2048;
        let mut bytes = Vec::with_capacity(len + 8);
        bytes.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0]);
        for _ in 0..len {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let byte = state as u8;
            // Keep noise from accidentally containing an MPEG frame sync.
            bytes.push(if byte == 0xFF { 0 } else { byte });
        }
        let extension = extensions[case % extensions.len()];
        let name = format!("fuzz-{case}.{extension}");
        let mut cursor = Cursor::new(bytes.clone());
        let result = read(&mut cursor, &name);
        assert!(result.is_err(), "random blob {case} parsed as Ok");
        if case % 20 == 0 {
            let path = dir.path().join(&name);
            fs::write(&path, &bytes).unwrap();
            assert!(read_file(&path).is_err());
        }
    }

    let huge_tag = [
        b'I', b'D', b'3', 4, 0, 0, 0x7f, 0x7f, 0x7f, 0x7f, 0, 0, 0, 0,
    ];
    let mut cursor = Cursor::new(huge_tag.to_vec());
    assert!(read(&mut cursor, "huge-id3.mp3").is_err());
}

#[test]
fn covers_lyrics_and_sidecars() {
    let dir = tempfile::tempdir().unwrap();

    let flac = dir.path().join("song.flac");
    fs::copy(fixture("sine-1.flac"), &flac).unwrap();
    let mut tag = Tag::new(TagType::VorbisComments);
    let _ = tag.insert_text(ItemKey::TrackTitle, "Covered".into());
    let _ = tag.insert_text(ItemKey::UnsyncLyrics, "[00:01.00]La la\n[00:02.00]Na na".into());
    tag.push_picture(
        Picture::unchecked(vec![1, 2, 3, 4])
            .pic_type(PictureType::Other)
            .mime_type(MimeType::Jpeg)
            .build(),
    );
    tag.push_picture(
        Picture::unchecked(PNG.to_vec())
            .pic_type(PictureType::CoverFront)
            .mime_type(MimeType::Png)
            .build(),
    );
    save_tags(&flac, tag);
    let meta = read_file(&flac).unwrap();
    assert!(meta.embedded_cover);
    assert_eq!(meta.embedded_lyrics.len(), 1);
    assert_eq!(meta.embedded_lyrics[0].format, LyricsFormat::Lrc);
    assert_eq!(meta.embedded_lyrics[0].layer, LyricsLayer::Main);
    assert_eq!(meta.embedded_lyrics[0].body, "[00:01.00]La la\n[00:02.00]Na na");
    assert_eq!(
        read_cover(&flac).unwrap().unwrap(),
        CoverImage {
            data: PNG.to_vec(),
            mime: "image/png".to_string(),
        }
    );

    for (ext, source) in [("mp3", "sine-1.mp3"), ("opus", "sine-1.opus"), ("m4a", "sine-1.m4a")] {
        let path = dir.path().join(format!("covered.{ext}"));
        fs::copy(fixture(source), &path).unwrap();
        let mut tag = Tag::new(tag_type_for(ext));
        tag.push_picture(
            Picture::unchecked(PNG.to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
        save_tags(&path, tag);
        assert!(read_file(&path).unwrap().embedded_cover, "{ext}");
        let cover = read_cover(&path).unwrap().unwrap();
        assert_eq!(cover.data, PNG.to_vec(), "{ext}");
    }

    let plain = dir.path().join("plain.flac");
    fs::copy(fixture("sine-1.flac"), &plain).unwrap();
    assert!(!read_file(&plain).unwrap().embedded_cover);
    assert_eq!(read_cover(&plain).unwrap(), None);
    let folder_path = dir.path().join("folder.jpg");
    fs::write(&folder_path, [0xFF, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0]).unwrap();
    let cover = read_cover(&plain).unwrap().unwrap();
    assert_eq!(cover.mime, "image/jpeg");
    assert_eq!(cover.data, vec![0xFFu8, 0xD8, 0xFF, 0xE0, 0, 0, 0, 0]);

    fs::write(dir.path().join("song.lrc"), "\u{feff}[00:10.00]line one\n").unwrap();
    fs::write(
        dir.path().join("song.ttml"),
        "<tt xmlns=\"http://www.w3.org/ns/ttml\"></tt>",
    )
    .unwrap();
    fs::write(dir.path().join("song.txt"), "just words\n").unwrap();
    let sidecars = find_sidecars(&flac);
    assert_eq!(sidecars.len(), 3);
    assert_eq!(sidecars[0].format, LyricsFormat::Ttml);
    assert_eq!(sidecars[1].format, LyricsFormat::Lrc);
    assert_eq!(sidecars[1].body, "[00:10.00]line one\n");
    assert_eq!(sidecars[2].format, LyricsFormat::Plain);
    assert_eq!(sidecars[2].body, "just words\n");
}
