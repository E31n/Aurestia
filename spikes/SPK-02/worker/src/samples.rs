//! The three real messages whose cost decides whether the page can live in another thread than the engine.

use au_contracts::audio::DspSettings;
use au_contracts::engine::{PlayStatus, PlaybackSlice, TrackPage};
use au_contracts::ids::{AlbumId, ArtistId, CoverId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    AlbumRef, ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::widget::WidgetFrame;
use spk02_shared::{Payload, Sample, ToPage};

use crate::{breathe, now, size, tell};

fn track(id: i64) -> Track {
    let format = AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(44_100),
        bit_depth: Some(16),
        channels: Some(2),
        bitrate_kbps: Some(912),
    };
    let album = AlbumRef {
        id: AlbumId(id / 11),
        title: format!("Painted Harbour · {}", id / 11),
    };
    let version = |source| TrackVersion {
        id: VersionId(id * 10 + source),
        source: SourceId(source),
        item: format!("music/The Quiet Station/Painted Harbour/{id:02} Glass Lantern.flac"),
        title: format!("Glass Lantern {id}"),
        album: Some(album.clone()),
        format,
        size_bytes: Some(31_415_926),
        availability: Availability::Local,
        gain: ReplayGain {
            track_db: Some(-7.3),
            track_peak: Some(0.98),
            album_db: Some(-7.9),
            album_peak: Some(0.99),
        },
    };
    Track {
        id: TrackId(id),
        title: format!("Glass Lantern {id}"),
        artists: vec![ArtistRef {
            id: ArtistId(id % 90),
            name: "The Quiet Station".into(),
        }],
        album: Some(album.clone()),
        disc_no: Some(1),
        track_no: Some((id % 11) as u16 + 1),
        year: Some(2019),
        genres: vec!["Ambient".into()],
        duration_ms: 214_000,
        cover: Some(CoverId(id / 11)),
        versions: vec![version(1), version(2)],
        state: TrackState {
            play_count: 12,
            added_at: 1_750_000_000_000,
            ..TrackState::default()
        },
        trim: Trim::default(),
        bpm: Some(118.0),
        key: None,
    }
}

/// Rows of an icon, two texts and a button, as in a list a widget shows: 300 blocks.
fn frame() -> WidgetFrame {
    let row = |line: usize| {
        serde_json::json!({ "kind": "row", "gap": 1.0, "align": "center", "justify": "start", "press": format!("row-{line}"), "children": [
            { "kind": "icon", "name": "music-2", "size": 3.0, "color": "ink" },
            { "kind": "text", "value": { "kind": "fixed", "value": format!("Glass Lantern {line}") }, "role": "title", "color": "ink", "align": "start", "lines": 1, "scale": 1.0, "grow": 1.0 },
            { "kind": "text", "value": { "kind": "fixed", "value": "3:34" }, "role": "label", "color": "inkMuted", "align": "end", "lines": 1, "scale": 1.0 },
            { "kind": "button", "icon": "play", "text": null, "look": "plain", "press": format!("play-{line}"), "label": "Play" }
        ] })
    };
    let rows: Vec<_> = (0..60).map(row).collect();
    let tree = serde_json::json!({ "root": { "kind": "scroll", "children": rows }, "revision": 7 });
    match serde_json::from_value(tree) {
        Ok(frame) => frame,
        Err(error) => {
            crate::failed("build a frame", &error);
            WidgetFrame::default()
        }
    }
}

pub async fn send(what: Sample, times: u32) {
    for _ in 0..times {
        let value = match what {
            Sample::Slice => Payload::Slice(PlaybackSlice {
                status: PlayStatus::Playing,
                play: 7,
                track: Some(track(41)),
                duration_ms: 214_000,
                position_ms: 61_000,
                dsp: DspSettings::default(),
                ..PlaybackSlice::default()
            }),
            Sample::Frame => Payload::Frame(frame()),
            Sample::Songs => Payload::Songs(TrackPage {
                items: (0..500).map(track).collect(),
                total: 50_000,
                offset: 0,
            }),
        };
        // Packed once more to know the time, the message itself says it.
        let began = now();
        size(&value);
        let made_ms = now() - began;
        tell(&ToPage::Sampled {
            made_ms,
            sent: js_sys::Date::now(),
            value,
        });
        breathe().await;
    }
}
