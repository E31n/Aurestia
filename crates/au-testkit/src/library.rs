//! Reproducible libraries, including albums with several artists and files with sparse tags.

use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;
use fastrand::Rng;

use crate::START;

const ADJECTIVES: &[&str] = &[
    "Glass", "Cold", "Hidden", "Painted", "Quiet", "Copper", "Electric", "Silver", "Lunar", "Distant", "Autumn",
    "Velvet", "Midnight", "Tiny", "Hollow", "Summer", "Faded", "Paper", "Pale", "Lucky",
];
const PLACES: &[&str] = &[
    "Station", "Crossing", "Library", "Sky", "Signal", "Street", "Harbour", "Radio", "Grove", "Window", "Moon", "Sea",
    "Island", "Beacon", "Lantern", "Viaduct", "Mountain", "Parade", "Garden", "Orchard",
];
const CJK: &[&str] = &[
    "月の窓",
    "봄의 바다",
    "雨中的车站",
    "夕暮れの灯台",
    "별빛 정원",
    "夏日小岛",
];
const GENRES: &[&str] = &["Jazz", "Ambient", "Indie", "Folk", "Electronic", "Pop", "Soul", "Rock"];

fn pick(rng: &mut Rng, names: &[&'static str]) -> &'static str {
    names[rng.u32(0..names.len() as u32) as usize]
}

fn name(rng: &mut Rng) -> String {
    format!("{} {}", pick(rng, ADJECTIVES), pick(rng, PLACES))
}

/// Generates exactly `tracks` rows. A larger library with the same seed starts with the same rows.
pub fn library(seed: u64, tracks: usize) -> Vec<RemoteTrack> {
    let mut rng = Rng::with_seed(seed);
    let mut rows = Vec::with_capacity(tracks);
    let mut album_id = 0;
    while rows.len() < tracks {
        album_id += 1;
        let compilation = rng.u32(0..100) < 8;
        let artist = if compilation {
            "Various Artists".into()
        } else {
            name(&mut rng)
        };
        let album = format!("{} · {album_id}", name(&mut rng));
        let genre = pick(&mut rng, GENRES);
        let year = rng.u16(1960..=2025);
        let cover = format!("cover-{album_id}");
        let songs = rng.u16(7..=14);
        let mut number = 0;
        for _ in 0..songs {
            if rows.len() == tracks {
                break;
            }
            let sparse = rng.u32(0..100) < 3;
            if !sparse {
                number += 1;
            }
            let title = if rng.u32(0..100) < 5 {
                pick(&mut rng, CJK).to_owned()
            } else {
                name(&mut rng)
            };
            let item = format!("item-{:08}", rows.len());
            let duration_ms = rng.u32(55_000..=480_000);
            let added = START - rng.i64(0..31_536_000_000);
            let (codec, extension, bitrate) = match rng.u32(0..4) {
                0 => (Codec::Opus, "opus", 160),
                1 => (Codec::Mp3, "mp3", 256),
                _ => (Codec::Flac, "flac", 900),
            };
            let format = AudioFormat {
                codec,
                sample_rate_hz: Some(if codec == Codec::Opus { 48_000 } else { 44_100 }),
                bit_depth: (codec == Codec::Flac).then_some(16),
                channels: Some(2),
                bitrate_kbps: Some(bitrate),
            };
            let path = format!("/data/music/{artist}/{album}/{item}.{extension}");
            rows.push(RemoteTrack {
                item,
                title,
                artists: if sparse {
                    vec![]
                } else if compilation {
                    vec![name(&mut rng)]
                } else {
                    vec![artist.clone()]
                },
                album: (!sparse).then(|| album.clone()),
                album_artist: (!sparse).then(|| artist.clone()),
                disc_no: (!sparse).then_some(1),
                track_no: (!sparse).then_some(number),
                year: (!sparse).then_some(year),
                genres: if sparse { vec![] } else { vec![genre.to_owned()] },
                duration_ms,
                format,
                size_bytes: Some(u64::from(duration_ms) * u64::from(bitrate) / 8),
                path: Some(path),
                cover_key: (!sparse).then(|| cover.clone()),
                mbid_recording: None,
                mbid_album: None,
                gain: ReplayGain::default(),
                liked: Some(false),
                rating: Some(0),
                play_count: Some(0),
                last_played_at: None,
                added_at: Some(added),
                modified_at: Some(added),
                compilation: (!sparse).then_some(compilation),
            });
        }
    }
    rows
}
