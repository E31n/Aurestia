//! Playlist files.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::engine::{Query, QueryResult, SearchHits, TrackPage};
use au_contracts::ids::{ArtistId, PlaylistId, SourceId, TrackId, VersionId};
use au_contracts::model::{
    ArtistRef, AudioFormat, Availability, Codec, ReplayGain, Track, TrackState, TrackVersion, Trim,
};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_testkit::{FakeEngine, FakeRuntime};
use au_ui_library::playlists::m3u::{Entry, export, find, parse};
use serde_json::json;

fn entry(artist: &str, title: &str, seconds: Option<u32>) -> Entry {
    Entry {
        artist: artist.into(),
        title: title.into(),
        seconds,
    }
}

fn track(id: i64, artist: &str, title: &str, seconds: u32, item: &str) -> Track {
    Track {
        id: TrackId(id),
        title: title.into(),
        artists: vec![ArtistRef {
            id: ArtistId(1),
            name: artist.into(),
        }],
        album: None,
        disc_no: None,
        track_no: None,
        year: None,
        genres: Vec::new(),
        duration_ms: seconds * 1000,
        cover: None,
        versions: vec![TrackVersion {
            id: VersionId(id),
            source: SourceId(1),
            item: item.into(),
            title: title.into(),
            album: None,
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: None,
                bit_depth: None,
                channels: None,
                bitrate_kbps: None,
            },
            size_bytes: None,
            availability: Availability::Local,
            gain: ReplayGain::default(),
        }],
        state: TrackState::default(),
        trim: Trim::default(),
        bpm: None,
        key: None,
    }
}

#[test]
fn files_of_other_players_are_read() {
    let text = "\u{feff}#EXTM3U\r\n#PLAYLIST:Evening\r\n#EXTINF:215,Harbor Trio - Paper Lanterns\r\nD:\\Music\\a.flac\r\n\
                #EXTINF:-1 group=\"x\",Quiet River\r\nhttp://example.com/stream\r\n\
                ../Harbor Trio/03. Harbor Trio - Silver Waves.mp3\r\n/music/99 Balloons.ogg\r\n\r\n";
    assert_eq!(
        parse(text),
        [
            entry("Harbor Trio", "Paper Lanterns", Some(215)),
            entry("", "Quiet River", None),
            entry("Harbor Trio", "Silver Waves", None),
            entry("", "Balloons", None),
        ]
    );
    assert_eq!(parse("#EXTM3U\n"), []);
}

#[test]
fn songs_are_found_again() {
    let engine = FakeEngine::new();
    let hits = |tracks| {
        QueryResult::Search(SearchHits {
            tracks,
            ..SearchHits::default()
        })
    };
    let ask = |text: &str| Query::Search {
        text: text.into(),
        limit: 20,
    };
    engine.answer(
        ask("Harbor Trio Paper Lanterns"),
        hits(vec![
            track(1, "Harbor Trio", "Paper Lanterns (Live)", 215, ""),
            track(2, "Somebody", "Paper Lanterns", 215, ""),
            track(3, "Harbor Trio", "Paper Lanterns", 400, ""),
            track(4, "Harbor Trio", "Paper lanterns!", 213, ""),
        ]),
    );
    engine.answer(ask(" Quiet River"), hits(Vec::new()));
    let entries = [
        entry("Harbor Trio", "Paper Lanterns", Some(215)),
        entry("", "Quiet River", None),
    ];
    let found = FakeRuntime::new().block_on(find(engine.as_ref(), &entries));
    assert_eq!(found, (vec![TrackId(4)], 1));
}

#[test]
fn a_saved_playlist_comes_back() {
    let engine = FakeEngine::new();
    let page = TrackPage {
        total: 2,
        offset: 0,
        items: vec![
            track(1, "Harbor Trio", "Paper Lanterns", 215, "r1/Harbor Trio/01.flac"),
            track(2, "Harbor Trio", "Silver Waves", 180, "elsewhere"),
        ],
    };
    engine.answer(
        Query::PlaylistItems {
            id: PlaylistId(7),
            offset: 0,
            limit: 500,
        },
        QueryResult::Tracks(page),
    );
    let sources = [SourceConfig {
        id: SourceId(1),
        kind: SourceKind::Local,
        name: "Music".into(),
        enabled: true,
        priority: 0,
        base_url: None,
        username: None,
        options: json!({"roots":[{"id":"r1","path":"D:\\Music\\"}]}),
    }];
    let text = FakeRuntime::new()
        .block_on(export(engine.as_ref(), PlaylistId(7), &sources))
        .expect("the file");
    assert_eq!(
        text,
        "#EXTM3U\n#EXTINF:215,Harbor Trio - Paper Lanterns\nD:\\Music\\Harbor Trio\\01.flac\n\
         #EXTINF:180,Harbor Trio - Silver Waves\nHarbor Trio - Silver Waves\n"
    );
    assert_eq!(parse(&text)[1], entry("Harbor Trio", "Silver Waves", Some(180)));
}
