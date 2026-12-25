//! Likes, playlists, playback reports, lyrics and similar songs.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::error::ErrorCode;
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::lyrics::{LyricsFormat, LyricsLayer, SyncLevel};
use au_contracts::platform::Secret;
use au_contracts::provider::{
    Capabilities, MediaProvider, PlaybackReport, PlaylistWrite, ReportState, SourceConfig, SourceKind,
};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_net::http::{Net, NetConfig};
use au_provider_subsonic::SubsonicProvider;
use au_testkit::{FixtureServer, Recorded, Route};
use serde_json::{Value, json};

const EXTENSIONS: &str = "/rest/getOpenSubsonicExtensions.view";
const PING: &str = "/rest/ping.view";
const STAR: &str = "/rest/star.view";
const UNSTAR: &str = "/rest/unstar.view";
const SET_RATING: &str = "/rest/setRating.view";
const GET_PLAYLISTS: &str = "/rest/getPlaylists.view";
const GET_PLAYLIST: &str = "/rest/getPlaylist.view";
const CREATE_PLAYLIST: &str = "/rest/createPlaylist.view";
const UPDATE_PLAYLIST: &str = "/rest/updatePlaylist.view";
const DELETE_PLAYLIST: &str = "/rest/deletePlaylist.view";
const REPORT_PLAYBACK: &str = "/rest/reportPlayback.view";
const SCROBBLE: &str = "/rest/scrobble.view";
const LYRICS_BY_SONG_ID: &str = "/rest/getLyricsBySongId.view";
const SONIC_SIMILAR: &str = "/rest/getSonicSimilarTracks.view";
const SIMILAR_SONGS2: &str = "/rest/getSimilarSongs2.view";
const SEARCH3: &str = "/rest/search3.view";

struct TokioRuntime;

impl Runtime for TokioRuntime {
    fn spawn(&self, _name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let handle = tokio::spawn(task).abort_handle();
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        Box::pin(async move {
            tokio::time::sleep(Duration::from_millis(ms)).await;
        })
    }

    fn unix_ms(&self) -> UnixMs {
        1_767_225_600_000
    }

    fn mono_ms(&self) -> u64 {
        0
    }
}

fn tokio_rt() -> Arc<dyn Runtime> {
    Arc::new(TokioRuntime)
}

fn config(base: &str, username: Option<&str>) -> SourceConfig {
    SourceConfig {
        id: SourceId(7),
        kind: SourceKind::Subsonic,
        name: "Test server".into(),
        enabled: true,
        priority: 0,
        base_url: Some(base.to_owned()),
        username: username.map(str::to_owned),
        options: json!({}),
    }
}

fn make_provider(cfg: SourceConfig, secret: Option<&str>) -> SubsonicProvider {
    let rt = tokio_rt();
    let net = Net::new(NetConfig::default(), rt.clone());
    SubsonicProvider::new(cfg, secret.map(Secret::new), net, rt)
}

fn ok_reply(extra: Value) -> Value {
    let mut map = serde_json::Map::new();
    map.insert("status".into(), json!("ok"));
    map.insert("version".into(), json!("1.16.1"));
    if let Value::Object(fields) = extra {
        for (key, value) in fields {
            map.insert(key, value);
        }
    }
    json!({ "subsonic-response": Value::Object(map) })
}

fn failed_reply(code: i32) -> Value {
    json!({
        "subsonic-response": {
            "status": "failed",
            "version": "1.16.1",
            "error": { "code": code, "message": "made up error" }
        }
    })
}

fn extension_reply(entries: &[(&str, &[u32])]) -> Value {
    let list: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let (name, versions) = *entry;
            let versions: Vec<Value> = versions.iter().map(|version| json!(*version)).collect();
            json!({ "name": name, "versions": versions })
        })
        .collect();
    ok_reply(json!({ "openSubsonicExtensions": list }))
}

fn ping_reply() -> Value {
    ok_reply(json!({
        "type": "navidrome",
        "serverVersion": "0.65.0 (test)",
        "openSubsonic": true
    }))
}

fn json_route(path: &str, body: Value) -> Route {
    Route::new(path, body.to_string().into_bytes()).kind("application/json")
}

fn path_of(recorded: &Recorded) -> &str {
    recorded.target.split('?').next().unwrap_or("")
}

fn all_params(recorded: &Recorded) -> Vec<(String, String)> {
    let mut params: Vec<(String, String)> = recorded
        .target
        .split_once('?')
        .map(|(_, query)| url::form_urlencoded::parse(query.as_bytes()).into_owned().collect())
        .unwrap_or_default();
    let content_type = recorded.header("content-type").unwrap_or("").to_ascii_lowercase();
    if content_type.contains("application/x-www-form-urlencoded") {
        params.extend(url::form_urlencoded::parse(recorded.body.as_slice()).into_owned());
    }
    params
}

fn param(params: &[(String, String)], key: &str) -> Option<String> {
    params
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.clone())
}

fn requests_to(server: &FixtureServer, path: &str) -> Vec<Recorded> {
    server
        .requests()
        .into_iter()
        .filter(|recorded| path_of(recorded) == path)
        .collect()
}

fn request_to(server: &FixtureServer, path: &str) -> Recorded {
    requests_to(server, path).pop().unwrap()
}

fn song_value(id: &str) -> Value {
    json!({
        "id": id,
        "isDir": false,
        "title": format!("Song {id}"),
        "album": "Made Up Album",
        "artist": "Made Up Artist",
        "suffix": "flac",
        "contentType": "audio/flac",
        "duration": 120,
        "mediaType": "song"
    })
}

fn playlist_reply(id: &str, name: &str, changed: Option<&str>, readonly: bool, entries: &[&str]) -> Value {
    let songs: Vec<Value> = entries.iter().map(|entry| song_value(entry)).collect();
    let mut playlist = json!({
        "id": id,
        "name": name,
        "owner": "listener",
        "public": false,
        "songCount": songs.len(),
        "duration": songs.len() * 120,
        "readonly": readonly,
        "entry": songs
    });
    if let Some(changed) = changed {
        playlist["changed"] = json!(changed);
    }
    ok_reply(json!({ "playlist": playlist }))
}

fn playlist_summary(id: &str, name: &str, changed: Option<&str>, readonly: bool) -> Value {
    let mut playlist = json!({
        "id": id,
        "name": name,
        "owner": "listener",
        "public": false,
        "songCount": 2,
        "duration": 240,
        "readonly": readonly
    });
    if let Some(changed) = changed {
        playlist["changed"] = json!(changed);
    }
    playlist
}

#[tokio::test]
async fn star_and_rating() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(PING, ping_reply()),
        json_route(STAR, ok_reply(json!({}))),
        json_route(UNSTAR, ok_reply(json!({}))),
        json_route(SET_RATING, ok_reply(json!({}))),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    provider.health().await.unwrap();
    assert!(
        provider
            .capabilities()
            .contains(Capabilities::LIKES | Capabilities::RATINGS)
    );

    provider.set_liked("song-1", true).await.unwrap();
    let star = all_params(&request_to(&server, STAR));
    assert_eq!(param(&star, "id").as_deref(), Some("song-1"));

    provider.set_liked("song-1", false).await.unwrap();
    let unstar = all_params(&request_to(&server, UNSTAR));
    assert_eq!(param(&unstar, "id").as_deref(), Some("song-1"));

    provider.set_rating("song-1", Some(4)).await.unwrap();
    let four = all_params(&request_to(&server, SET_RATING));
    assert_eq!(param(&four, "id").as_deref(), Some("song-1"));
    assert_eq!(param(&four, "rating").as_deref(), Some("4"));

    provider.set_rating("song-1", Some(0)).await.unwrap();
    let cleared = all_params(&request_to(&server, SET_RATING));
    assert_eq!(param(&cleared, "rating").as_deref(), Some("0"));

    provider.set_rating("song-1", None).await.unwrap();
    let cleared_again = all_params(&request_to(&server, SET_RATING));
    assert_eq!(param(&cleared_again, "rating").as_deref(), Some("0"));

    let missing = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(STAR, failed_reply(70)),
    ])
    .await;
    let provider = make_provider(config(&missing.url(), Some("listener")), Some("s3cr3t"));
    let error = provider.set_liked("gone", true).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn playlist_replace_is_atomic_enough() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(
            GET_PLAYLIST,
            playlist_reply(
                "pl-1",
                "Server Playlist",
                Some("2024-01-02T03:04:05Z"),
                false,
                &["song-a", "song-b", "song-a"],
            ),
        ),
        json_route(CREATE_PLAYLIST, ok_reply(json!({}))),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));

    let stale = provider
        .write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: vec!["song-a".into()],
            base: Some("2024-01-01T00:00:00Z".into()),
        })
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::Conflict);
    assert!(requests_to(&server, CREATE_PLAYLIST).is_empty());

    let wanted = vec!["song-a".to_owned(), "song-b".to_owned(), "song-a".to_owned()];
    let answer = provider
        .write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: wanted.clone(),
            base: Some("2024-01-02T03:04:05Z".into()),
        })
        .await
        .unwrap();
    assert_eq!(answer.key, "pl-1");
    assert_eq!(answer.name, "Server Playlist");
    assert_eq!(answer.items, wanted);
    assert_eq!(answer.revision.as_deref(), Some("2024-01-02T03:04:05Z"));
    assert!(answer.writable);
    let create = request_to(&server, CREATE_PLAYLIST);
    assert_eq!(create.method, "GET");
    let params = all_params(&create);
    assert_eq!(param(&params, "playlistId").as_deref(), Some("pl-1"));
    let sent: Vec<String> = params
        .iter()
        .filter(|(key, _)| key == "songId")
        .map(|(_, value)| value.clone())
        .collect();
    assert_eq!(sent, wanted);

    let long: Vec<String> = (0..80)
        .map(|index| format!("long-song-id-{index:04}-padding"))
        .collect();
    provider
        .write_playlist(&PlaylistWrite::Replace {
            key: "pl-1".into(),
            items: long.clone(),
            base: Some("2024-01-02T03:04:05Z".into()),
        })
        .await
        .unwrap();
    let create = request_to(&server, CREATE_PLAYLIST);
    assert_eq!(create.method, "POST");
    assert!(!create.target.contains('?'));
    assert!(
        create
            .header("content-type")
            .unwrap_or("")
            .contains("application/x-www-form-urlencoded")
    );
    let params = all_params(&create);
    let sent: Vec<String> = params
        .iter()
        .filter(|(key, _)| key == "songId")
        .map(|(_, value)| value.clone())
        .collect();
    assert_eq!(sent, long);
    assert!(
        provider
            .capabilities()
            .contains(Capabilities::PLAYLISTS_READ | Capabilities::PLAYLISTS_WRITE)
    );
}

#[tokio::test]
async fn playlists_list_in_order() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(
            GET_PLAYLISTS,
            ok_reply(json!({
                "playlists": { "playlist": [playlist_summary("pl-1", "Road Trip", Some("2024-05-06T07:08:09Z"), true)] }
            })),
        ),
        json_route(
            GET_PLAYLIST,
            playlist_reply(
                "pl-1",
                "Road Trip",
                Some("2024-05-06T07:08:09Z"),
                true,
                &["song-b", "song-a", "song-b"],
            ),
        ),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    let rows = provider.playlists().await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].key, "pl-1");
    assert_eq!(rows[0].name, "Road Trip");
    assert_eq!(
        rows[0].items,
        vec!["song-b".to_owned(), "song-a".to_owned(), "song-b".to_owned()]
    );
    assert_eq!(rows[0].revision.as_deref(), Some("2024-05-06T07:08:09Z"));
    assert!(!rows[0].writable);
    assert_eq!(requests_to(&server, GET_PLAYLISTS).len(), 1);
    let detail = all_params(&request_to(&server, GET_PLAYLIST));
    assert_eq!(param(&detail, "id").as_deref(), Some("pl-1"));
}

#[tokio::test]
async fn playlist_create_rename_and_delete() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(
            CREATE_PLAYLIST,
            ok_reply(json!({
                "playlist": {
                    "id": "pl-new",
                    "name": "Fresh",
                    "songCount": 1,
                    "duration": 120
                }
            })),
        ),
        json_route(
            GET_PLAYLIST,
            playlist_reply("pl-new", "Fresh", Some("2024-02-03T04:05:06Z"), false, &["song-a"]),
        ),
        json_route(UPDATE_PLAYLIST, ok_reply(json!({}))),
        json_route(DELETE_PLAYLIST, ok_reply(json!({}))),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));

    let created = provider
        .write_playlist(&PlaylistWrite::Create {
            name: "Fresh".into(),
            items: vec!["song-a".into()],
        })
        .await
        .unwrap();
    assert_eq!(created.key, "pl-new");
    let create = all_params(&request_to(&server, CREATE_PLAYLIST));
    assert_eq!(param(&create, "name").as_deref(), Some("Fresh"));
    assert_eq!(param(&create, "songId").as_deref(), Some("song-a"));

    let renamed = provider
        .write_playlist(&PlaylistWrite::Rename {
            key: "pl-new".into(),
            name: "Renamed".into(),
            base: Some("2024-02-03T04:05:06Z".into()),
        })
        .await
        .unwrap();
    assert_eq!(renamed.key, "pl-new");
    let update = all_params(&request_to(&server, UPDATE_PLAYLIST));
    assert_eq!(param(&update, "playlistId").as_deref(), Some("pl-new"));
    assert_eq!(param(&update, "name").as_deref(), Some("Renamed"));

    let deleted = provider
        .write_playlist(&PlaylistWrite::Delete {
            key: "pl-new".into(),
            base: Some("2024-02-03T04:05:06Z".into()),
        })
        .await
        .unwrap();
    assert_eq!(deleted.key, "pl-new");
    assert!(deleted.items.is_empty());
    assert!(deleted.revision.is_none());
    let delete = all_params(&request_to(&server, DELETE_PLAYLIST));
    assert_eq!(param(&delete, "id").as_deref(), Some("pl-new"));
}

#[tokio::test]
async fn report_uses_best_api() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[("playbackReport", &[1])])),
        json_route(PING, ping_reply()),
        json_route(REPORT_PLAYBACK, ok_reply(json!({}))),
        json_route(SCROBBLE, ok_reply(json!({}))),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    provider.health().await.unwrap();
    assert!(provider.capabilities().contains(Capabilities::REPORT));
    let states = [
        (ReportState::Started, "starting"),
        (ReportState::Progress, "playing"),
        (ReportState::Paused, "paused"),
        (ReportState::Stopped, "stopped"),
    ];
    let report = |state| PlaybackReport {
        item: "song-1".into(),
        state,
        position_ms: 12_000,
        started_at: 1_767_225_600_000,
        rate: 1.5,
    };
    for (state, _) in states.iter().copied() {
        provider.report(&report(state)).await.unwrap();
    }
    let calls = requests_to(&server, REPORT_PLAYBACK);
    assert_eq!(calls.len(), states.len());
    for (call, (_, expected)) in calls.iter().zip(states.iter().copied()) {
        let params = all_params(call);
        assert_eq!(param(&params, "mediaId").as_deref(), Some("song-1"));
        assert_eq!(param(&params, "mediaType").as_deref(), Some("song"));
        assert_eq!(param(&params, "positionMs").as_deref(), Some("12000"));
        assert_eq!(param(&params, "state").as_deref(), Some(expected));
        assert_eq!(param(&params, "playbackRate").as_deref(), Some("1.5"));
        assert_eq!(param(&params, "ignoreScrobble").as_deref(), Some("true"));
    }
    assert!(requests_to(&server, SCROBBLE).is_empty());
    provider.report(&report(ReportState::Scrobble)).await.unwrap();
    assert_eq!(
        requests_to(&server, REPORT_PLAYBACK).len(),
        states.len(),
        "a play that counts is no state"
    );
    assert_eq!(submissions(&server), ["true"]);

    let plain = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(PING, ping_reply()),
        json_route(SCROBBLE, ok_reply(json!({}))),
    ])
    .await;
    let provider = make_provider(config(&plain.url(), Some("listener")), Some("s3cr3t"));
    provider.health().await.unwrap();
    assert!(provider.capabilities().contains(Capabilities::REPORT));
    for (state, _) in states.iter().copied() {
        provider.report(&report(state)).await.unwrap();
    }
    provider.report(&report(ReportState::Scrobble)).await.unwrap();
    assert!(requests_to(&plain, REPORT_PLAYBACK).is_empty());
    assert_eq!(submissions(&plain), ["false", "true"], "one listen counts once");
}

/// What each `scrobble` request said, in order.
fn submissions(server: &FixtureServer) -> Vec<String> {
    requests_to(server, SCROBBLE)
        .iter()
        .map(|call| {
            let params = all_params(call);
            assert_eq!(param(&params, "id").as_deref(), Some("song-1"));
            assert_eq!(param(&params, "time").as_deref(), Some("1767225600000"));
            param(&params, "submission").unwrap()
        })
        .collect()
}

fn lyrics_reply() -> Value {
    ok_reply(json!({
        "lyricsList": {
            "structuredLyrics": [
                {
                    "kind": "main",
                    "lang": "ja",
                    "synced": true,
                    "line": [
                        { "start": 1000, "end": 2200, "value": "さくら" }
                    ],
                    "cueLine": [
                        {
                            "index": 0,
                            "start": 1000,
                            "end": 2200,
                            "value": "さくら",
                            "cue": [
                                { "start": 1000, "end": 1400, "value": "さ", "byteStart": 0, "byteEnd": 2 },
                                { "start": 1400, "end": 1800, "value": "く", "byteStart": 3, "byteEnd": 5 },
                                { "start": 1800, "end": 2200, "value": "ら", "byteStart": 6, "byteEnd": 8 }
                            ]
                        }
                    ]
                },
                {
                    "kind": "translation",
                    "lang": "en",
                    "synced": true,
                    "line": [
                        { "start": 1000, "end": 2200, "value": "made up cherry blossom" }
                    ]
                }
            ]
        }
    }))
}

#[tokio::test]
async fn word_lyrics() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[("songLyrics", &[1, 2])])),
        json_route(PING, ping_reply()),
        json_route(LYRICS_BY_SONG_ID, lyrics_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    assert!(
        !provider
            .capabilities()
            .contains(Capabilities::LYRICS | Capabilities::WORD_LYRICS)
    );
    provider.health().await.unwrap();
    assert!(
        provider
            .capabilities()
            .contains(Capabilities::LYRICS | Capabilities::WORD_LYRICS)
    );

    let raws = provider.lyrics("song-1").await.unwrap();
    let request = all_params(&request_to(&server, LYRICS_BY_SONG_ID));
    assert_eq!(param(&request, "id").as_deref(), Some("song-1"));
    assert_eq!(param(&request, "enhanced").as_deref(), Some("true"));
    assert_eq!(raws.len(), 2);
    assert_eq!(raws[0].format, LyricsFormat::Structured);
    assert_eq!(raws[0].layer, LyricsLayer::Main);
    assert_eq!(raws[0].lang.as_deref(), Some("ja"));
    assert_eq!(raws[1].format, LyricsFormat::Structured);
    assert_eq!(raws[1].layer, LyricsLayer::Translation);
    assert_eq!(raws[1].lang.as_deref(), Some("en"));

    let doc = au_lyrics::structured::from_structured(&raws).unwrap();
    assert_eq!(doc.sync, SyncLevel::Word);
    assert_eq!(doc.lines.len(), 1);
    let line = &doc.lines[0];
    assert_eq!(line.text, "さくら");
    let ranges: Vec<(u32, u32)> = line.words.iter().map(|word| (word.from, word.to)).collect();
    assert_eq!(ranges, vec![(0, 3), (3, 6), (6, 9)]);
    for (word, expected) in line.words.iter().zip(["さ", "く", "ら"]) {
        let from = usize::try_from(word.from).unwrap();
        let to = usize::try_from(word.to).unwrap();
        assert_eq!(line.text.get(from..to), Some(expected));
    }
    assert_eq!(line.translation.as_deref(), Some("made up cherry blossom"));
}

#[tokio::test]
async fn similar() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[("sonicSimilarity", &[1])])),
        json_route(
            SONIC_SIMILAR,
            ok_reply(json!({
                "sonicMatch": [
                    { "entry": song_value("song-2"), "similarity": 0.95 },
                    { "entry": song_value("song-3"), "similarity": 0.88 }
                ]
            })),
        ),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    let rows = provider.similar("song-1", 5).await.unwrap();
    assert!(provider.capabilities().contains(Capabilities::SIMILAR));
    let request = all_params(&request_to(&server, SONIC_SIMILAR));
    assert_eq!(param(&request, "id").as_deref(), Some("song-1"));
    assert_eq!(param(&request, "count").as_deref(), Some("5"));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].item, "song-2");
    assert!((rows[0].score - 0.95).abs() < 1e-6);
    assert_eq!(rows[1].item, "song-3");
    assert!((rows[1].score - 0.88).abs() < 1e-6);

    let plain = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(
            SIMILAR_SONGS2,
            ok_reply(json!({
                "similarSongs2": {
                    "song": [song_value("song-4"), song_value("song-5")]
                }
            })),
        ),
    ])
    .await;
    let provider = make_provider(config(&plain.url(), Some("listener")), Some("s3cr3t"));
    let rows = provider.similar("song-1", 2).await.unwrap();
    assert!(requests_to(&plain, SONIC_SIMILAR).is_empty());
    let request = all_params(&request_to(&plain, SIMILAR_SONGS2));
    assert_eq!(param(&request, "id").as_deref(), Some("song-1"));
    assert_eq!(param(&request, "count").as_deref(), Some("2"));
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].item, "song-4");
    assert_eq!(rows[1].item, "song-5");
    assert!(rows.iter().all(|row| row.score == 0.0));

    assert!(provider.similar("song-1", 0).await.unwrap().is_empty());
    assert_eq!(requests_to(&plain, SIMILAR_SONGS2).len(), 1);
}

#[tokio::test]
async fn a_song_without_a_rating_is_unrated() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[])),
        json_route(
            SEARCH3,
            ok_reply(json!({ "searchResult3": { "song": [song_value("song-1")] } })),
        ),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    let found = provider.search("made up", 5).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].rating, Some(0));
}

#[tokio::test]
async fn old_server_degrades() {
    let server = FixtureServer::start(vec![json_route(
        PING,
        ok_reply(json!({ "type": "subsonic", "serverVersion": "1.16.1" })),
    )])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    let health = provider.health().await.unwrap();
    assert_eq!(health.server_name, "subsonic");
    assert_eq!(health.server_version.as_deref(), Some("1.16.1"));
    assert!(health.warning.is_none());
    let capabilities = provider.capabilities();
    assert_eq!(health.capabilities, capabilities);
    assert!(capabilities.contains(
        Capabilities::INDEXABLE
            | Capabilities::LIVE_SEARCH
            | Capabilities::LIKES
            | Capabilities::RATINGS
            | Capabilities::PLAYLISTS_READ
            | Capabilities::PLAYLISTS_WRITE
            | Capabilities::SIMILAR
            | Capabilities::REPORT
            | Capabilities::TRANSCODE
    ));
    assert!(!capabilities.contains(
        Capabilities::LYRICS | Capabilities::WORD_LYRICS | Capabilities::QUEUE_SYNC | Capabilities::CHANGE_FEED
    ));
    let requests = server.requests().len();
    let _ = provider.capabilities();
    let _ = provider.capabilities();
    assert_eq!(server.requests().len(), requests);
    let error = provider.lyrics("song-1").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Unsupported);

    let v1 = FixtureServer::start(vec![
        json_route(EXTENSIONS, extension_reply(&[("songLyrics", &[1])])),
        json_route(PING, ping_reply()),
    ])
    .await;
    let provider = make_provider(config(&v1.url(), Some("listener")), Some("s3cr3t"));
    provider.health().await.unwrap();
    let capabilities = provider.capabilities();
    assert!(capabilities.contains(Capabilities::LYRICS));
    assert!(!capabilities.contains(Capabilities::WORD_LYRICS));
}
