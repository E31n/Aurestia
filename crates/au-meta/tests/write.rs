//! Writing tags into downloads and reading them back.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::path::Path;

use au_contracts::error::ErrorCode;
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, RawLyrics};
use au_contracts::model::ReplayGain;
use au_contracts::provider::RemoteTrack;
use au_meta::cover::read_cover;
use au_meta::read::read_file;
use au_meta::sidecar::find_sidecars;
use au_meta::write::write_tags;
use au_testkit::audio_files::fixture;
use lofty::file::TaggedFileExt;
use lofty::tag::ItemKey;

const FORMATS: [(&str, &str); 5] = [
    ("flac", "sine-1.flac"),
    ("mp3", "sine-1.mp3"),
    ("m4a", "sine-1.m4a"),
    ("opus", "sine-1.opus"),
    ("ogg", "sine-1.ogg"),
];

fn filled_track(path: &Path) -> RemoteTrack {
    let mut track = read_file(path).unwrap().track;
    track.item = "server-item/01".to_string();
    track.title = "Tëst Made Up Song".to_string();
    track.artists = vec!["Alpha Artist".to_string(), "Beta Artist".to_string()];
    track.album = Some("Made Up Album".to_string());
    track.album_artist = Some("Album Artist".to_string());
    track.disc_no = Some(1);
    track.track_no = Some(3);
    track.year = Some(2004);
    track.genres = vec!["Electronic".to_string(), "Made Up Genre".to_string()];
    track.mbid_recording = Some("11111111-2222-3333-4444-555555555555".to_string());
    track.mbid_album = Some("66666666-7777-8888-9999-aaaaaaaaaaaa".to_string());
    track.gain = ReplayGain {
        track_db: Some(-6.5),
        track_peak: Some(0.987),
        album_db: Some(-7.25),
        album_peak: Some(1.012),
    };
    track.liked = Some(true);
    track.rating = Some(5);
    track.play_count = Some(42);
    track.last_played_at = Some(1_700_000_000_000);
    track.added_at = Some(1_700_000_100_000);
    track.cover_key = Some("server-cover-key".to_string());
    track.compilation = Some(true);
    track
}

fn cover_png() -> Vec<u8> {
    let image = image::RgbImage::from_pixel(1600, 800, image::Rgb([30, 120, 200]));
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgb8(image)
        .write_with_encoder(image::codecs::png::PngEncoder::new(&mut bytes))
        .unwrap();
    bytes
}

fn assert_tags_equal(after: &RemoteTrack, input: &RemoteTrack, ext: &str) {
    // A file cannot carry `item` (the store's key), `path`, `size_bytes` or `modified_at` (they describe the
    // file itself), `cover_key` (it only names a server cover), or the user's state (`liked`, `rating`,
    // `play_count`, `last_played_at`, `added_at`). Audio properties come from the audio stream, not the written
    // tags; `bitrate_kbps` is computed from the container size, so for Opus the comment padding can move it.
    let mut expected = input.clone();
    expected.item = after.item.clone();
    expected.path = after.path.clone();
    expected.size_bytes = after.size_bytes;
    expected.modified_at = after.modified_at;
    expected.cover_key = None;
    expected.liked = None;
    expected.rating = None;
    expected.play_count = None;
    expected.last_played_at = None;
    expected.added_at = None;
    expected.duration_ms = after.duration_ms;
    expected.format = after.format;
    assert_eq!(after, &expected, "{ext}");

    assert_eq!(after.duration_ms, input.duration_ms, "{ext}");
    assert_eq!(after.format.codec, input.format.codec, "{ext}");
    assert_eq!(after.format.sample_rate_hz, input.format.sample_rate_hz, "{ext}");
    assert_eq!(after.format.bit_depth, input.format.bit_depth, "{ext}");
    assert_eq!(after.format.channels, input.format.channels, "{ext}");
}

fn assert_dir_only(dir: &Path, expected: &[String], label: &str) {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut wanted = expected.to_vec();
    wanted.sort();
    assert_eq!(names, wanted, "{label}");
}

#[test]
fn write_then_read_is_equal() {
    let dir = tempfile::tempdir().unwrap();
    let cover = cover_png();
    for (ext, source) in FORMATS {
        let folder = dir.path().join(ext);
        fs::create_dir(&folder).unwrap();
        let path = folder.join(format!("song.{ext}"));
        fs::copy(fixture(source), &path).unwrap();
        let input = filled_track(&path);
        write_tags(&path, &input, Some(&cover), &[]).unwrap();

        let meta = read_file(&path).unwrap();
        assert!(meta.embedded_cover, "{ext}");
        let embedded = read_cover(&path).unwrap().unwrap();
        assert_eq!(embedded.mime, "image/jpeg", "{ext}");
        assert!(embedded.data.starts_with(&[0xFF, 0xD8]), "{ext}");
        let decoded = image::load_from_memory(&embedded.data).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (1200, 600), "{ext}");

        assert_tags_equal(&meta.track, &input, ext);
        assert_eq!(meta.track.item, format!("song.{ext}"), "{ext}");
        assert_eq!(meta.track.cover_key, None, "{ext}");
        assert_eq!(meta.track.liked, None, "{ext}");
        assert_eq!(meta.track.rating, None, "{ext}");
        assert_eq!(meta.track.play_count, None, "{ext}");
        assert_eq!(meta.track.last_played_at, None, "{ext}");
        assert_eq!(meta.track.added_at, None, "{ext}");
        assert_dir_only(&folder, &[format!("song.{ext}")], ext);
    }
}

#[test]
fn synced_lyrics_kept() {
    let dir = tempfile::tempdir().unwrap();
    let lrc_body = "[la:eng]\n[00:01.00]First made up line\n[00:02.00]Second made up line";
    let ttml_body = r#"<?xml version="1.0" encoding="UTF-8"?>
<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="1s" end="2s">First made up line</p></div></body></tt>"#;
    let lrc = RawLyrics {
        format: LyricsFormat::Lrc,
        lang: Some("eng".to_string()),
        body: lrc_body.to_string(),
        layer: LyricsLayer::Main,
    };
    let ttml = RawLyrics {
        format: LyricsFormat::Ttml,
        lang: None,
        body: ttml_body.to_string(),
        layer: LyricsLayer::Main,
    };

    for (ext, source) in FORMATS {
        let folder = dir.path().join(ext);
        fs::create_dir(&folder).unwrap();
        let path = folder.join(format!("song.{ext}"));
        fs::copy(fixture(source), &path).unwrap();
        let input = filled_track(&path);
        write_tags(&path, &input, None, &[lrc.clone(), ttml.clone()]).unwrap();

        let meta = read_file(&path).unwrap();
        assert_eq!(meta.embedded_lyrics.len(), 1, "{ext}");
        assert_eq!(meta.embedded_lyrics[0], lrc, "{ext}");

        // The field players read: USLT for ID3v2, LYRICS for Vorbis comments, and ©lyr for MP4 (which lofty
        // exposes as Lyrics). A custom tag would not be read by other players.
        let field = if ext == "mp3" {
            ItemKey::UnsyncLyrics
        } else {
            ItemKey::Lyrics
        };
        let tagged = lofty::read_from_path(&path).unwrap();
        let tag = tagged.primary_tag().unwrap_or_else(|| panic!("{ext}: no primary tag"));
        assert!(
            tag.items()
                .any(|item| item.key() == field && item.value().text() == Some(lrc_body)),
            "{ext}: LRC is not in {field:?}"
        );

        let sidecar_path = folder.join("song.ttml");
        assert_eq!(fs::read_to_string(&sidecar_path).unwrap(), ttml_body, "{ext}");
        assert_eq!(find_sidecars(&path), vec![ttml.clone()], "{ext}");
        assert!(!folder.join("song.lrc").exists(), "{ext}");
        assert_dir_only(&folder, &["song.ttml".to_string(), format!("song.{ext}")], ext);
    }
}

#[test]
fn audio_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let cover = cover_png();
    let lrc = RawLyrics {
        format: LyricsFormat::Lrc,
        lang: Some("eng".to_string()),
        body: "[00:01.00]Made up line".to_string(),
        layer: LyricsLayer::Main,
    };
    let ttml = RawLyrics {
        format: LyricsFormat::Ttml,
        lang: None,
        body: "<tt xmlns=\"http://www.w3.org/ns/ttml\"><body><div><p begin=\"1s\" end=\"2s\">Made up line</p></div></body></tt>".to_string(),
        layer: LyricsLayer::Main,
    };

    for (ext, source) in FORMATS {
        let folder = dir.path().join(ext);
        fs::create_dir(&folder).unwrap();
        let path = folder.join(format!("song.{ext}"));
        fs::copy(fixture(source), &path).unwrap();
        let before = read_file(&path).unwrap().track;
        let before_audio = audio_payload(ext, &fs::read(&path).unwrap());
        let input = filled_track(&path);
        write_tags(&path, &input, Some(&cover), &[lrc.clone(), ttml.clone()]).unwrap();
        let after_audio = audio_payload(ext, &fs::read(&path).unwrap());
        assert_eq!(after_audio, before_audio, "{ext}: audio payload changed");

        let after = read_file(&path).unwrap().track;
        assert_eq!(after.duration_ms, before.duration_ms, "{ext}");
        assert_eq!(after.format.codec, before.format.codec, "{ext}");
        assert_eq!(after.format.sample_rate_hz, before.format.sample_rate_hz, "{ext}");
        assert_eq!(after.format.bit_depth, before.format.bit_depth, "{ext}");
        assert_eq!(after.format.channels, before.format.channels, "{ext}");
    }
}

#[test]
fn power_cut_is_safe() {
    let dir = tempfile::tempdir().unwrap();

    let good = dir.path().join("good");
    fs::create_dir(&good).unwrap();
    let path = good.join("song.flac");
    fs::copy(fixture("sine-1.flac"), &path).unwrap();
    let before = fs::read(&path).unwrap();
    let input = filled_track(&path);
    write_tags(&path, &input, None, &[]).unwrap();
    assert_ne!(fs::read(&path).unwrap(), before);
    assert_dir_only(&good, &["song.flac".to_string()], "successful write");

    // Unreadable audio fails after the working copy was made; the original stays and the copy is removed.
    let broken = dir.path().join("broken");
    fs::create_dir(&broken).unwrap();
    let broken_path = broken.join("broken.flac");
    let garbage = b"this is not an audio file".to_vec();
    fs::write(&broken_path, &garbage).unwrap();
    let error = write_tags(&broken_path, &input, None, &[]).unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);
    assert_eq!(fs::read(&broken_path).unwrap(), garbage);
    assert_dir_only(&broken, &["broken.flac".to_string()], "unreadable audio");

    // An invalid cover fails before anything is created beside the file.
    let covered = dir.path().join("covered");
    fs::create_dir(&covered).unwrap();
    let covered_path = covered.join("song.flac");
    fs::copy(fixture("sine-1.flac"), &covered_path).unwrap();
    let untouched = fs::read(&covered_path).unwrap();
    let error = write_tags(&covered_path, &input, Some(b"not a picture"), &[]).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(fs::read(&covered_path).unwrap(), untouched);
    assert_dir_only(&covered, &["song.flac".to_string()], "invalid cover");

    // A failed sidecar replace happens before the audio file is renamed over the original.
    let sidecar = dir.path().join("sidecar");
    fs::create_dir(&sidecar).unwrap();
    let sidecar_path = sidecar.join("song.flac");
    fs::copy(fixture("sine-1.flac"), &sidecar_path).unwrap();
    let untouched = fs::read(&sidecar_path).unwrap();
    fs::create_dir(sidecar.join("song.ttml")).unwrap();
    let lyrics = [RawLyrics {
        format: LyricsFormat::Ttml,
        lang: None,
        body: "<tt/>".to_string(),
        layer: LyricsLayer::Main,
    }];
    assert!(write_tags(&sidecar_path, &input, None, &lyrics).is_err());
    assert_eq!(fs::read(&sidecar_path).unwrap(), untouched);
    assert_dir_only(
        &sidecar,
        &["song.flac".to_string(), "song.ttml".to_string()],
        "blocked sidecar",
    );

    // A missing file fails without creating anything.
    let missing = dir.path().join("missing.mp3");
    let error = write_tags(&missing, &input, None, &[]).unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(!missing.exists());
    assert_dir_only(
        dir.path(),
        &[
            "broken".to_string(),
            "covered".to_string(),
            "good".to_string(),
            "sidecar".to_string(),
        ],
        "root",
    );
}

fn audio_payload(ext: &str, bytes: &[u8]) -> Vec<Vec<u8>> {
    match ext {
        "flac" => flac_audio(bytes),
        "mp3" => vec![mp3_audio(bytes).to_vec()],
        "m4a" => mp4_mdat(bytes),
        "opus" | "ogg" => ogg_packets_without_comment(bytes),
        other => panic!("unexpected extension {other}"),
    }
}

fn flac_audio(bytes: &[u8]) -> Vec<Vec<u8>> {
    assert!(bytes.starts_with(b"fLaC"));
    let mut pos = 4usize;
    let mut streaminfo = Vec::new();
    loop {
        let header = bytes[pos];
        let last = (header & 0x80) != 0;
        let kind = header & 0x7f;
        let length = (usize::from(bytes[pos + 1]) << 16)
            | (usize::from(bytes[pos + 2]) << 8)
            | usize::from(bytes[pos + 3]);
        let start = pos + 4;
        let end = start + length;
        if kind == 0 {
            streaminfo = bytes[start..end].to_vec();
        }
        pos = end;
        if last {
            break;
        }
    }
    vec![streaminfo, bytes[pos..].to_vec()]
}

fn mp3_audio(bytes: &[u8]) -> &[u8] {
    let mut start = 0usize;
    while bytes.len() >= start + 10 && &bytes[start..start + 3] == b"ID3" {
        let flags = bytes[start + 5];
        let size = (usize::from(bytes[start + 6]) << 21)
            | (usize::from(bytes[start + 7]) << 14)
            | (usize::from(bytes[start + 8]) << 7)
            | usize::from(bytes[start + 9]);
        let footer = if (flags & 0x10) != 0 { 10 } else { 0 };
        start += 10 + size + footer;
    }
    let mut end = bytes.len();
    if end >= start + 128 && &bytes[end - 128..end - 125] == b"TAG" {
        end -= 128;
    }
    &bytes[start..end]
}

fn mp4_mdat(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut pieces = Vec::new();
    let mut pos = 0usize;
    while pos + 8 <= bytes.len() {
        let size32 = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
        let kind = &bytes[pos + 4..pos + 8];
        let (header, size) = if size32 == 1 {
            let mut extended = [0u8; 8];
            extended.copy_from_slice(&bytes[pos + 8..pos + 16]);
            (16usize, usize::try_from(u64::from_be_bytes(extended)).unwrap())
        } else if size32 == 0 {
            (8usize, bytes.len() - pos)
        } else {
            (8usize, usize::try_from(size32).unwrap())
        };
        assert!(size >= header, "bad mp4 box");
        if kind == b"mdat" {
            pieces.push(bytes[pos + header..pos + size].to_vec());
        }
        pos += size;
    }
    pieces
}

fn ogg_packets_without_comment(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    let mut current = Vec::new();
    let mut pos = 0usize;
    while pos + 27 <= bytes.len() {
        assert_eq!(&bytes[pos..pos + 4], b"OggS");
        let segments = usize::from(bytes[pos + 26]);
        let lace_start = pos + 27;
        let table_end = lace_start + segments;
        let mut payload_pos = table_end;
        for &segment in &bytes[lace_start..table_end] {
            let length = usize::from(segment);
            current.extend_from_slice(&bytes[payload_pos..payload_pos + length]);
            payload_pos += length;
            if segment < 255 {
                packets.push(std::mem::take(&mut current));
            }
        }
        pos = payload_pos;
    }
    packets
        .into_iter()
        .enumerate()
        .filter(|(index, _)| *index != 1)
        .map(|(_, packet)| packet)
        .collect()
}
