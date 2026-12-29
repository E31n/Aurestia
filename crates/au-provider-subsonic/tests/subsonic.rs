//! Talking to a Subsonic server over real sockets.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;
use std::time::Duration;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, UnixMs};
use au_contracts::model::Codec;
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{
    Capabilities, MediaProvider, RemoteTrack, SourceConfig, SourceKind, StreamRequest, StreamSource,
};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_net::http::{BodyStream, CertificateRules, Net, NetConfig, Transport, TransportRequest};
use au_provider_subsonic::SubsonicProvider;
use au_testkit::{FakeSink, FixtureServer, Recorded, Route};
use md5::{Digest, Md5};
use serde_json::{Value, json};
use url::Url;

const EXTENSIONS: &str = "/rest/getOpenSubsonicExtensions.view";
const PING: &str = "/rest/ping.view";
const SCAN_STATUS: &str = "/rest/getScanStatus.view";
const ALBUM_LIST2: &str = "/rest/getAlbumList2.view";
const ALBUM: &str = "/rest/getAlbum.view";
const SONG: &str = "/rest/getSong.view";
const SEARCH3: &str = "/rest/search3.view";
const COVER: &str = "/rest/getCoverArt.view";
const DECISION: &str = "/rest/getTranscodeDecision.view";
const STREAM: &str = "/rest/stream.view";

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

struct CertTransport;

impl Transport for CertTransport {
    fn execute(&self, _request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async {
            Err(CoreError::new(
                ErrorCode::Certificate {
                    sha256: "aabbcc".into(),
                },
                "the certificate is not trusted",
            ))
        })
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

fn extensions_reply(names: &[&str]) -> Value {
    let list: Vec<Value> = names
        .iter()
        .map(|name| json!({ "name": name, "versions": [1] }))
        .collect();
    ok_reply(json!({ "openSubsonicExtensions": list }))
}

fn ping_reply() -> Value {
    named_ping_reply("navidrome", "0.65.0 (test)")
}

fn named_ping_reply(kind: &str, version: &str) -> Value {
    ok_reply(json!({
        "type": kind,
        "serverVersion": version,
        "openSubsonic": true
    }))
}

fn json_route(path: &str, body: Value) -> Route {
    Route::new(path, body.to_string().into_bytes()).kind("application/json")
}

fn scan_status_reply(scanning: bool) -> Value {
    ok_reply(json!({ "scanStatus": { "scanning": scanning, "count": 2 } }))
}

fn album_value(id: &str, name: &str, created: &str, song_count: u32) -> Value {
    json!({
        "id": id,
        "name": name,
        "artist": "Album Artist",
        "artistId": "artist-album",
        "coverArt": format!("cover-{id}"),
        "songCount": song_count,
        "duration": 445,
        "created": created,
        "year": 2024,
        "genre": "Ambient",
        "musicBrainzId": "album-mbid",
        "isCompilation": true,
        "genres": [{ "name": "Ambient" }],
        "artists": [{ "id": "artist-album", "name": "Album Artist" }],
        "displayArtist": "Album Artist"
    })
}

fn album_list_reply(albums: Vec<Value>) -> Value {
    ok_reply(json!({ "albumList2": { "album": albums } }))
}

fn album_detail_reply(album: Value, songs: Vec<Value>) -> Value {
    let mut object = match album {
        Value::Object(map) => map,
        _ => serde_json::Map::new(),
    };
    object.insert("song".into(), Value::Array(songs));
    ok_reply(json!({ "album": Value::Object(object) }))
}

fn simple_song(id: &str, title: &str) -> Value {
    json!({
        "id": id,
        "parent": "al-1",
        "isDir": false,
        "title": title,
        "album": "First Light",
        "artist": "Album Artist",
        "track": 1,
        "discNumber": 1,
        "year": 2024,
        "coverArt": "cover-al-1",
        "size": 1000,
        "contentType": "audio/flac",
        "suffix": "flac",
        "duration": 100,
        "bitRate": 800,
        "bitDepth": 16,
        "samplingRate": 44100,
        "channelCount": 2,
        "path": format!("Album Artist/First Light/{id}.flac"),
        "created": "2024-01-02T00:00:00Z",
        "mediaType": "song"
    })
}

fn song_reply(song: Value) -> Value {
    ok_reply(json!({ "song": song }))
}

fn search_reply(songs: Vec<Value>) -> Value {
    ok_reply(json!({ "searchResult3": { "song": songs } }))
}

fn decision_reply() -> Value {
    ok_reply(json!({
        "transcodeDecision": {
            "canDirectPlay": false,
            "canTranscode": true,
            "transcodeParams": "made-up-params",
            "transcodeStream": {
                "protocol": "http",
                "container": "ogg",
                "codec": "opus",
                "audioChannels": 2,
                "audioBitrate": 128000,
                "audioSamplerate": 48000,
                "audioBitdepth": 16
            }
        }
    }))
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

fn md5_hex(text: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(text.as_bytes());
    let digest = hasher.finalize();
    let bytes: &[u8] = digest.as_ref();
    let mut out = String::new();
    for &byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn ms(text: &str) -> UnixMs {
    text.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

#[tokio::test]
async fn health_names_the_problem() {
    let secret = "s3cr3t pass";

    for code in [40, 41, 44] {
        let server = FixtureServer::start(vec![
            json_route(EXTENSIONS, extensions_reply(&[])),
            json_route(PING, failed_reply(code)),
        ])
        .await;
        let provider = make_provider(config(&server.url(), Some("listener")), Some(secret));
        let error = provider.health().await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Unauthorized, "code {code}");
        assert!(!error.message.contains("s3cr3t"));
    }

    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        Route::new(PING, Vec::new()).status(401),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some(secret));
    assert_eq!(provider.health().await.unwrap_err().code, ErrorCode::Unauthorized);

    let server = FixtureServer::start(vec![
        Route::new(EXTENSIONS, b"<!DOCTYPE html><html><body>hello</body></html>".to_vec()).kind("text/html"),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some(secret));
    let error = provider.health().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(error.message, "not a Subsonic server");

    for code in [20, 30] {
        let server = FixtureServer::start(vec![
            json_route(EXTENSIONS, extensions_reply(&[])),
            json_route(PING, failed_reply(code)),
        ])
        .await;
        let provider = make_provider(config(&server.url(), Some("listener")), Some(secret));
        assert_eq!(
            provider.health().await.unwrap_err().code,
            ErrorCode::Unsupported,
            "code {code}"
        );
    }

    let rt = tokio_rt();
    let net = Net::new(
        NetConfig {
            certificates: Arc::new(CertificateRules::new()),
            transport: Some(Arc::new(CertTransport)),
        },
        rt.clone(),
    );
    let mut cfg = config("https://music.example.invalid/", Some("listener"));
    cfg.options = json!({ "certificateSha256": "aabbcc" });
    let provider = SubsonicProvider::new(cfg, Some(Secret::new(secret)), net.clone(), rt);
    assert!(
        net.certificates()
            .accepts(&Service::Source(SourceId(7)), "music.example.invalid", "aabbcc")
    );
    let error = provider.health().await.unwrap_err();
    assert_eq!(
        error.code,
        ErrorCode::Certificate {
            sha256: "aabbcc".into()
        }
    );
}

#[tokio::test]
async fn reads_extensions_not_names() {
    let navidrome = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&["songLyrics"])),
        json_route(PING, named_ping_reply("navidrome", "0.65.0 (test)")),
        json_route(SONG, song_reply(simple_song("song-1", "Made Up Song"))),
    ])
    .await;
    let provider = make_provider(config(&navidrome.url(), Some("listener")), Some("s3cr3t"));
    let health = provider.health().await.unwrap();
    assert_eq!(health.server_name, "navidrome");
    assert_eq!(health.server_version.as_deref(), Some("0.65.0 (test)"));
    let capabilities = provider.capabilities();
    assert!(capabilities.contains(Capabilities::INDEXABLE | Capabilities::LIVE_SEARCH | Capabilities::TRANSCODE));
    assert!(capabilities.contains(Capabilities::LYRICS | Capabilities::LIKES | Capabilities::RATINGS));
    assert!(!capabilities.contains(Capabilities::WORD_LYRICS));
    let ping = request_to(&navidrome, PING);
    assert_eq!(ping.method, "GET");
    assert!(param(&all_params(&ping), "u").is_some());

    let request = StreamRequest {
        max_kbps: Some(128),
        accept: Vec::new(),
        start_ms: 30_000,
    };
    let source = provider.resolve("song-1", &request).await.unwrap();
    let StreamSource::Http { url, .. } = source else {
        panic!("expected an HTTP stream");
    };
    let stream_url = Url::parse(url.expose()).unwrap();
    let query: Vec<(String, String)> = stream_url.query_pairs().into_owned().collect();
    assert_eq!(param(&query, "format").as_deref(), Some("opus"));
    assert_eq!(param(&query, "maxBitRate").as_deref(), Some("128"));
    assert_eq!(param(&query, "timeOffset"), None);
    assert!(requests_to(&navidrome, DECISION).is_empty());

    let other = FixtureServer::start(vec![
        json_route(
            EXTENSIONS,
            extensions_reply(&["formPost", "transcodeOffset", "transcoding"]),
        ),
        json_route(PING, named_ping_reply("other", "1.0")),
        json_route(SONG, song_reply(simple_song("song-1", "Made Up Song"))),
        json_route(DECISION, decision_reply()),
    ])
    .await;
    let provider = make_provider(config(&other.url(), Some("listener")), Some("s3cr3t"));
    provider.health().await.unwrap();
    let ping = request_to(&other, PING);
    assert_eq!(ping.method, "POST");
    assert_eq!(param(&all_params(&ping), "u").as_deref(), Some("listener"));

    let source = provider.resolve("song-1", &request).await.unwrap();
    let StreamSource::Http { url, .. } = source else {
        panic!("expected an HTTP stream");
    };
    let stream_url = Url::parse(url.expose()).unwrap();
    let query: Vec<(String, String)> = stream_url.query_pairs().into_owned().collect();
    assert_eq!(param(&query, "timeOffset").as_deref(), Some("30"));
    assert_eq!(requests_to(&other, DECISION).len(), 1);
}

#[tokio::test]
async fn api_key_or_token() {
    let api_key = "nds_made_up_key_0123456789";
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&["apiKeyAuthentication"])),
        json_route(PING, ping_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), None), Some(api_key));
    provider.health().await.unwrap();
    let params = all_params(&request_to(&server, PING));
    assert_eq!(param(&params, "apiKey").as_deref(), Some(api_key));
    assert_eq!(param(&params, "u"), None);
    assert_eq!(param(&params, "t"), None);
    assert_eq!(param(&params, "s"), None);
    assert_eq!(param(&params, "p"), None);

    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&["apiKeyAuthentication"])),
        json_route(PING, ping_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t pass"));
    provider.health().await.unwrap();
    let params = all_params(&request_to(&server, PING));
    assert_eq!(param(&params, "apiKey"), None);
    assert_eq!(param(&params, "u").as_deref(), Some("listener"));
    let salt = param(&params, "s").unwrap();
    assert_eq!(param(&params, "t"), Some(md5_hex(&format!("s3cr3t pass{salt}"))));

    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&["formPost"])),
        json_route(PING, ping_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t pass"));
    provider.health().await.unwrap();
    let ping = request_to(&server, PING);
    assert_eq!(ping.method, "POST");
    assert!(!ping.target.contains('?'));
    assert!(!String::from_utf8_lossy(&ping.body).contains("s3cr3t"));
    let params = all_params(&ping);
    assert_eq!(param(&params, "u").as_deref(), Some("listener"));
    let salt = param(&params, "s").unwrap();
    assert_eq!(param(&params, "t"), Some(md5_hex(&format!("s3cr3t pass{salt}"))));
    assert_eq!(param(&params, "p"), None);

    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(PING, ping_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t pass"));
    provider.health().await.unwrap();
    let ping = request_to(&server, PING);
    assert_eq!(ping.method, "GET");
    assert!(!ping.target.contains("s3cr3t"));
    assert!(!String::from_utf8_lossy(&ping.body).contains("s3cr3t"));
    let params = all_params(&ping);
    let salt = param(&params, "s").unwrap();
    assert_eq!(param(&params, "t"), Some(md5_hex(&format!("s3cr3t pass{salt}"))));
    assert_eq!(param(&params, "p"), None);

    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(PING, ping_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), None), Some(api_key));
    assert_eq!(provider.health().await.unwrap_err().code, ErrorCode::Unauthorized);
}

#[tokio::test]
async fn incomplete_or_repeating_album_pages_stop_the_scan() {
    let full = (0..500).map(|n| json!({"id": n.to_string()})).collect();
    for response in [ok_reply(json!({})), album_list_reply(full)] {
        let server = FixtureServer::start(vec![
            json_route(EXTENSIONS, extensions_reply(&[])),
            json_route(SCAN_STATUS, scan_status_reply(false)),
            json_route(ALBUM_LIST2, response),
        ])
        .await;
        let provider = make_provider(config(&server.url(), Some("listener")), Some("fixture"));
        let mut sink = FakeSink::new();
        let result = tokio::time::timeout(Duration::from_secs(5), provider.scan(None, &mut sink))
            .await
            .unwrap();
        assert_eq!(result.unwrap_err().code, ErrorCode::Corrupt);
        assert!(sink.batches().is_empty());
        assert!(requests_to(&server, ALBUM_LIST2).len() <= 2);
    }
}

#[tokio::test]
async fn incremental_scan() {
    let list_album = album_value("al-1", "First Light", "2024-01-01T00:00:00Z", 2);
    let detail = album_detail_reply(
        list_album.clone(),
        vec![simple_song("s1", "One"), simple_song("s2", "Two")],
    );
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&["formPost"])),
        json_route(SCAN_STATUS, scan_status_reply(false)),
        json_route(ALBUM_LIST2, album_list_reply(vec![list_album.clone()])),
        json_route(ALBUM, detail),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    let mut sink = FakeSink::new();
    let cursor = provider.scan(None, &mut sink).await.unwrap();
    assert_eq!(requests_to(&server, ALBUM).len(), 1);
    assert_eq!(requests_to(&server, ALBUM_LIST2).len(), 1);
    let list_request = request_to(&server, ALBUM_LIST2);
    assert_eq!(list_request.method, "POST");
    let list_params = all_params(&list_request);
    assert_eq!(param(&list_params, "type").as_deref(), Some("alphabeticalByName"));
    assert_eq!(param(&list_params, "size").as_deref(), Some("500"));
    assert_eq!(param(&list_params, "offset").as_deref(), Some("0"));
    let first_upserts: Vec<RemoteTrack> = sink
        .batches()
        .iter()
        .flat_map(|batch| batch.upserts.iter().cloned())
        .collect();
    assert_eq!(first_upserts.len(), 2);
    assert_eq!(sink.batches().last().unwrap().total, Some(2));
    assert_eq!(sink.batches().last().unwrap().done, 2);

    let mut second = FakeSink::new();
    let second_cursor = provider.scan(Some(cursor.clone()), &mut second).await.unwrap();
    assert_eq!(second_cursor, cursor);
    assert_eq!(
        requests_to(&server, ALBUM).len(),
        1,
        "unchanged albums must not be fetched again"
    );
    assert_eq!(requests_to(&server, ALBUM_LIST2).len(), 2);
    assert!(second.batches().is_empty());
    assert_eq!(second.seen().to_vec(), vec!["s1".to_owned(), "s2".to_owned()]);

    let scanning = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SCAN_STATUS, scan_status_reply(true)),
        json_route(ALBUM_LIST2, album_list_reply(vec![list_album.clone()])),
        json_route(
            ALBUM,
            album_detail_reply(list_album.clone(), vec![simple_song("s1", "One")]),
        ),
    ])
    .await;
    let provider_scanning = make_provider(config(&scanning.url(), Some("listener")), Some("s3cr3t"));
    let mut idle = FakeSink::new();
    assert_eq!(
        provider_scanning.scan(Some(cursor.clone()), &mut idle).await.unwrap(),
        cursor
    );
    assert!(requests_to(&scanning, ALBUM_LIST2).is_empty());
    assert!(requests_to(&scanning, ALBUM).is_empty());
    let mut full = FakeSink::new();
    assert_eq!(
        provider_scanning.scan(None, &mut full).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    assert!(requests_to(&scanning, ALBUM_LIST2).is_empty());

    let changed_list = album_value("al-1", "First Light (Remastered)", "2024-01-01T00:00:00Z", 1);
    let changed_server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SCAN_STATUS, scan_status_reply(false)),
        json_route(ALBUM_LIST2, album_list_reply(vec![changed_list.clone()])),
        json_route(ALBUM, album_detail_reply(changed_list, vec![simple_song("s2", "Two")])),
    ])
    .await;
    let provider_changed = make_provider(config(&changed_server.url(), Some("listener")), Some("s3cr3t"));
    let mut changed_sink = FakeSink::new();
    let next_cursor = provider_changed
        .scan(Some(cursor.clone()), &mut changed_sink)
        .await
        .unwrap();
    assert_ne!(next_cursor, cursor);
    assert_eq!(requests_to(&changed_server, ALBUM).len(), 1);
    let removed: Vec<String> = changed_sink
        .batches()
        .iter()
        .flat_map(|batch| batch.removed.iter().cloned())
        .collect();
    assert_eq!(removed, vec!["s1".to_owned()]);
    let upserted: Vec<String> = changed_sink
        .batches()
        .iter()
        .flat_map(|batch| batch.upserts.iter().map(|track| track.item.clone()))
        .collect();
    assert_eq!(upserted, vec!["s2".to_owned()]);
    let last = changed_sink.batches().last().unwrap();
    assert_eq!(last.total, Some(2));
    assert_eq!(last.done, 2);

    let mut cancelled = FakeSink::new().cancel_after(0);
    assert_eq!(
        provider.scan(None, &mut cancelled).await.unwrap_err().code,
        ErrorCode::Cancelled
    );
}

#[tokio::test]
async fn maps_everything() {
    let album = json!({
        "id": "al-9",
        "name": "Signals in the Dark",
        "artist": "Album Artist",
        "artistId": "ar-album",
        "coverArt": "cover-album-level",
        "songCount": 2,
        "duration": 445,
        "created": "2024-05-01T10:20:30Z",
        "year": 2023,
        "genre": "Ambient",
        "musicBrainzId": "album-mbid-123",
        "isCompilation": true,
        "genres": [{ "name": "Ambient" }],
        "artists": [{ "id": "ar-album", "name": "Album Artist" }],
        "displayArtist": "Album Artist"
    });
    let night = json!({
        "id": "song-1",
        "parent": "al-9",
        "isDir": false,
        "title": "Night Drive",
        "album": "Signals in the Dark",
        "artist": "A Singer",
        "track": 7,
        "discNumber": 2,
        "year": 2024,
        "coverArt": "cover-song",
        "size": 45_678_901,
        "contentType": "audio/flac",
        "suffix": "flac",
        "duration": 245,
        "bitRate": 900,
        "bitDepth": 24,
        "samplingRate": 96_000,
        "channelCount": 2,
        "path": "A Singer/Signals in the Dark/07.flac",
        "playCount": 12,
        "created": "2024-06-02T03:04:05.678Z",
        "starred": "2024-06-03T00:00:00Z",
        "userRating": 4,
        "played": "2024-06-04T05:06:07Z",
        "musicBrainzId": "recording-mbid-456",
        "mediaType": "song",
        "genres": [{ "name": "Electronic" }, { "name": "Night" }],
        "artists": [{ "id": "ar-1", "name": "A Singer" }, { "id": "ar-2", "name": "Second Voice" }],
        "displayArtist": "A Singer feat. Second Voice",
        "albumArtists": [{ "id": "ar-album", "name": "Album Artist" }],
        "displayAlbumArtist": "Album Artist",
        "replayGain": { "trackGain": -6.5, "trackPeak": 0.75, "albumGain": -5.25, "albumPeak": 0.5 }
    });
    let legacy = json!({
        "id": "song-2",
        "isDir": false,
        "title": "Second Song",
        "album": "Signals in the Dark",
        "artist": "Legacy Artist",
        "track": 2,
        "genre": "Rock",
        "suffix": "mp3",
        "contentType": "audio/mpeg",
        "duration": 200,
        "bitRate": 320,
        "path": "Legacy Artist/Second Song.mp3",
        "mediaType": "song"
    });
    let cover_bytes = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00];
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SCAN_STATUS, scan_status_reply(false)),
        json_route(ALBUM_LIST2, album_list_reply(vec![album.clone()])),
        json_route(ALBUM, album_detail_reply(album, vec![night.clone(), legacy])),
        json_route(SEARCH3, search_reply(vec![night])),
        Route::new(COVER, cover_bytes.clone()).kind("image/jpeg"),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t"));
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    let tracks: Vec<RemoteTrack> = sink
        .batches()
        .iter()
        .flat_map(|batch| batch.upserts.iter().cloned())
        .collect();
    assert_eq!(tracks.len(), 2);
    let first = tracks.iter().find(|track| track.item == "song-1").unwrap();
    assert_eq!(first.title, "Night Drive");
    assert_eq!(first.artists, vec!["A Singer".to_owned(), "Second Voice".to_owned()]);
    assert_eq!(first.album.as_deref(), Some("Signals in the Dark"));
    assert_eq!(first.album_artist.as_deref(), Some("Album Artist"));
    assert_eq!(first.disc_no, Some(2));
    assert_eq!(first.track_no, Some(7));
    assert_eq!(first.year, Some(2024));
    assert_eq!(first.genres, vec!["Electronic".to_owned(), "Night".to_owned()]);
    assert_eq!(first.duration_ms, 245_000);
    assert_eq!(first.format.codec, Codec::Flac);
    assert_eq!(first.format.sample_rate_hz, Some(96_000));
    assert_eq!(first.format.bit_depth, Some(24));
    assert_eq!(first.format.channels, Some(2));
    assert_eq!(first.format.bitrate_kbps, Some(900));
    assert_eq!(first.size_bytes, Some(45_678_901));
    assert_eq!(first.path.as_deref(), Some("A Singer/Signals in the Dark/07.flac"));
    assert_eq!(first.cover_key.as_deref(), Some("cover-song"));
    assert_eq!(first.mbid_recording.as_deref(), Some("recording-mbid-456"));
    assert_eq!(first.mbid_album.as_deref(), Some("album-mbid-123"));
    assert_eq!(first.gain.track_db, Some(-6.5));
    assert_eq!(first.gain.track_peak, Some(0.75));
    assert_eq!(first.gain.album_db, Some(-5.25));
    assert_eq!(first.gain.album_peak, Some(0.5));
    assert_eq!(first.liked, Some(true));
    assert_eq!(first.rating, Some(4));
    assert_eq!(first.play_count, Some(12));
    assert_eq!(first.last_played_at, Some(ms("2024-06-04T05:06:07Z")));
    assert_eq!(first.added_at, Some(ms("2024-06-02T03:04:05.678Z")));
    assert_eq!(first.compilation, Some(true));

    let second = tracks.iter().find(|track| track.item == "song-2").unwrap();
    assert_eq!(second.artists, vec!["Legacy Artist".to_owned()]);
    assert_eq!(second.album_artist.as_deref(), Some("Album Artist"));
    assert_eq!(second.year, Some(2023));
    assert_eq!(second.genres, vec!["Rock".to_owned()]);
    assert_eq!(second.format.codec, Codec::Mp3);
    assert_eq!(second.format.bit_depth, None);
    assert_eq!(second.added_at, Some(ms("2024-05-01T10:20:30Z")));
    assert_eq!(second.compilation, Some(true));

    let cover = provider.cover("cover-song", 300).await.unwrap();
    assert_eq!(cover, cover_bytes);
    let cover_params = all_params(&request_to(&server, COVER));
    assert_eq!(param(&cover_params, "id").as_deref(), Some("cover-song"));
    assert_eq!(param(&cover_params, "size").as_deref(), Some("300"));

    let found = provider.search("night", 10).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].item, "song-1");
    assert_eq!(found[0].title, "Night Drive");
    let search_params = all_params(&request_to(&server, SEARCH3));
    assert_eq!(param(&search_params, "query").as_deref(), Some("night"));
    assert_eq!(param(&search_params, "songCount").as_deref(), Some("10"));
    assert_eq!(param(&search_params, "artistCount").as_deref(), Some("0"));
    assert_eq!(param(&search_params, "albumCount").as_deref(), Some("0"));
}

#[tokio::test]
async fn stream_request() {
    let song = json!({
        "id": "song-1",
        "isDir": false,
        "title": "Made Up Song",
        "album": "Signals",
        "artist": "Artist",
        "suffix": "flac",
        "contentType": "audio/flac",
        "size": 12_345_678,
        "duration": 240,
        "bitRate": 900,
        "bitDepth": 24,
        "samplingRate": 96_000,
        "channelCount": 2,
        "created": "2024-01-01T00:00:00Z",
        "mediaType": "song"
    });
    let server = FixtureServer::start(vec![
        json_route(
            EXTENSIONS,
            extensions_reply(&["formPost", "transcodeOffset", "transcoding"]),
        ),
        json_route(PING, ping_reply()),
        json_route(SONG, song_reply(song)),
        json_route(DECISION, decision_reply()),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("s3cr3t pass"));
    provider.health().await.unwrap();

    let original = provider
        .resolve(
            "song-1",
            &StreamRequest {
                max_kbps: None,
                accept: Vec::new(),
                start_ms: 0,
            },
        )
        .await
        .unwrap();
    let StreamSource::Http {
        url,
        headers,
        supports_range,
        content_length,
        expires_at,
        format,
    } = original
    else {
        panic!("expected an HTTP stream");
    };
    assert!(headers.is_empty());
    assert!(supports_range);
    assert_eq!(content_length, Some(12_345_678));
    assert_eq!(expires_at, None);
    assert_eq!(format.codec, Codec::Flac);
    assert_eq!(format.bit_depth, Some(24));
    let parsed = Url::parse(url.expose()).unwrap();
    assert_eq!(parsed.path(), STREAM);
    let query: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    assert_eq!(param(&query, "id").as_deref(), Some("song-1"));
    assert_eq!(param(&query, "format"), None);
    assert_eq!(param(&query, "maxBitRate"), None);
    assert_eq!(param(&query, "timeOffset"), None);
    assert_eq!(param(&query, "p"), None);
    assert!(requests_to(&server, DECISION).is_empty());

    let capped = provider
        .resolve(
            "song-1",
            &StreamRequest {
                max_kbps: Some(128),
                accept: Vec::new(),
                start_ms: 0,
            },
        )
        .await
        .unwrap();
    let decisions = requests_to(&server, DECISION);
    assert_eq!(decisions.len(), 1);
    let decision_request = &decisions[0];
    assert_eq!(decision_request.method, "POST");
    assert!(
        decision_request
            .header("content-type")
            .unwrap()
            .contains("application/json")
    );
    let decision_params = all_params(decision_request);
    assert_eq!(param(&decision_params, "mediaId").as_deref(), Some("song-1"));
    assert_eq!(param(&decision_params, "mediaType").as_deref(), Some("song"));
    assert_eq!(param(&decision_params, "u").as_deref(), Some("listener"));
    let body: Value = serde_json::from_slice(&decision_request.body).unwrap();
    assert_eq!(body["name"].as_str(), Some("Aurestia"));
    assert_eq!(body["maxAudioBitrate"].as_u64(), Some(128_000));
    assert!(
        body["transcodingProfiles"]
            .as_array()
            .is_some_and(|profiles| !profiles.is_empty())
    );
    let StreamSource::Http {
        url,
        supports_range,
        content_length,
        format,
        ..
    } = capped
    else {
        panic!("expected an HTTP stream");
    };
    assert!(!supports_range);
    assert_eq!(content_length, None);
    assert_eq!(format.codec, Codec::Opus);
    assert_eq!(format.bitrate_kbps, Some(128));
    let parsed = Url::parse(url.expose()).unwrap();
    let query: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    assert_eq!(param(&query, "format").as_deref(), Some("opus"));
    assert_eq!(param(&query, "maxBitRate").as_deref(), Some("128"));
    assert_eq!(param(&query, "timeOffset"), None);
    assert_eq!(param(&query, "p"), None);

    let seeking = provider
        .resolve(
            "song-1",
            &StreamRequest {
                max_kbps: Some(128),
                accept: vec![Codec::Opus],
                start_ms: 45_000,
            },
        )
        .await
        .unwrap();
    let StreamSource::Http { url, .. } = seeking else {
        panic!("expected an HTTP stream");
    };
    let parsed = Url::parse(url.expose()).unwrap();
    let query: Vec<(String, String)> = parsed.query_pairs().into_owned().collect();
    assert_eq!(param(&query, "timeOffset").as_deref(), Some("45"));
    assert_eq!(param(&query, "format").as_deref(), Some("opus"));
    assert_eq!(param(&query, "maxBitRate").as_deref(), Some("128"));
    assert_eq!(requests_to(&server, DECISION).len(), 2);
}

// FixtureServer matches paths only. Route later search pages by their actual offset.
struct PageTransport(Arc<Net>);

impl Transport for PageTransport {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async move {
            let mut url = request.url;
            if url.path().ends_with("/search3.view") {
                let page = url
                    .query_pairs()
                    .chain(url::form_urlencoded::parse(request.body.as_bytes()))
                    .find(|(key, offset)| {
                        matches!(key.as_ref(), "songOffset" | "artistOffset") && offset.as_ref() != "0"
                    })
                    .map(|(key, offset)| format!("/{key}/{offset}"));
                if let Some(page) = page {
                    url.set_path(&page);
                }
            }
            let mut forwarded = au_net::http::Request::new(request.method, url, request.service);
            forwarded.headers = request.headers;
            forwarded.body = request.body;
            self.0.open(forwarded).await
        })
    }
}

fn paged_provider(cfg: SourceConfig) -> SubsonicProvider {
    let rt = tokio_rt();
    let inner = Net::new(NetConfig::default(), rt.clone());
    let net = Net::new(
        NetConfig {
            certificates: Arc::new(CertificateRules::new()),
            transport: Some(Arc::new(PageTransport(inner))),
        },
        rt.clone(),
    );
    SubsonicProvider::new(cfg, Some(Secret::new("fixture")), net, rt)
}

#[tokio::test]
async fn capped_pages_keep_selected_album_metadata_without_importing_siblings() {
    let songs = (0..100)
        .map(|n| json!({"id":format!("song-{n}"),"title":"First","albumId":"selected"}))
        .collect();
    let album = album_value("selected", "Shared album", "2024-01-01T00:00:00Z", 102);
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SCAN_STATUS, scan_status_reply(false)),
        json_route(
            "/rest/getMusicFolders.view",
            ok_reply(json!({"musicFolders":{"musicFolder":{"id":1,"name":"First"}}})),
        ),
        json_route(SEARCH3, search_reply(songs)),
        json_route(
            "/songOffset/100",
            search_reply(vec![json!({"id":"last","title":"Last","albumId":"selected"})]),
        ),
        json_route("/songOffset/101", search_reply(vec![])),
        json_route(
            ALBUM,
            album_detail_reply(album, vec![simple_song("not-selected", "Hidden")]),
        ),
    ])
    .await;
    let mut cfg = config(&server.url(), Some("listener"));
    cfg.options["libraryIds"] = json!(["1"]);
    let mut sink = FakeSink::new();
    paged_provider(cfg).scan(None, &mut sink).await.unwrap();
    let tracks: Vec<_> = sink.batches().iter().flat_map(|batch| &batch.upserts).collect();
    assert_eq!(tracks.len(), 101);
    assert_eq!(tracks[100].item, "last");
    assert!(tracks.iter().all(|track| track.item != "not-selected"));
    assert_eq!(tracks[100].compilation, Some(true));
    assert_eq!(tracks[100].mbid_album.as_deref(), Some("album-mbid"));
    assert_eq!(tracks[100].album.as_deref(), Some("Shared album"));
    assert_eq!(tracks[100].album_artist.as_deref(), Some("Album Artist"));
    assert_eq!(tracks[100].cover_key.as_deref(), Some("cover-selected"));
    assert_eq!(tracks[100].year, Some(2024));
    assert_eq!(requests_to(&server, ALBUM).len(), 1);
    assert_eq!(
        param(&all_params(&request_to(&server, ALBUM)), "id").as_deref(),
        Some("selected")
    );
    assert_eq!(requests_to(&server, "/songOffset/101").len(), 1);
}

#[tokio::test]
async fn selected_folders_scope_songs_portraits_and_exact_artist_bios() {
    let folders = "/rest/getMusicFolders.view";
    let info = "/rest/getArtistInfo2.view";
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SCAN_STATUS, scan_status_reply(false)),
        json_route(
            folders,
            ok_reply(json!({"musicFolders":{"musicFolder":[
                {"id":1,"name":"First"},{"id":"2","name":"Second"},{"id":3,"name":"Other"}
            ]}})),
        ),
        json_route(
            SEARCH3,
            ok_reply(json!({"searchResult3":{
                "song":[simple_song("song", "Song")],
                "artist":[{"id":"other","name":"Fable Duo"},{"id":"art","name":"Fable","coverArt":"photo"}]
            }})),
        ),
        json_route("/songOffset/1", search_reply(vec![])),
        json_route(
            "/artistOffset/2",
            ok_reply(json!({"searchResult3":{"artist":[{"id":"more","name":"Later","coverArt":"next"}]}})),
        ),
        json_route("/artistOffset/3", ok_reply(json!({"searchResult3":{}}))),
        json_route(
            info,
            ok_reply(json!({"artistInfo2":{"biography":"  <i>Two</i> &amp; one  "}})),
        ),
    ])
    .await;
    let mut cfg = config(&server.url(), Some("listener"));
    cfg.options["libraryIds"] = json!(["1", "2"]);
    let provider = paged_provider(cfg.clone());
    assert_eq!(provider.libraries().await.unwrap().len(), 3);
    let mut sink = FakeSink::new();
    provider.scan(None, &mut sink).await.unwrap();
    assert_eq!(sink.batches().iter().map(|b| b.upserts.len()).sum::<usize>(), 1);
    assert_eq!(provider.search("Song", 5).await.unwrap().len(), 1);
    let pictures = provider.artist_pictures().await.unwrap();
    assert_eq!(pictures["fable"], "photo");
    assert_eq!(pictures["later"], "next");
    assert_eq!(requests_to(&server, "/artistOffset/3").len(), 2);
    assert_eq!(provider.artist_bio("Unknown").await.unwrap(), None);
    assert_eq!(
        provider.artist_bio("Fable").await.unwrap().as_deref(),
        Some("Two & one")
    );
    assert_eq!(requests_to(&server, info).len(), 1);
    assert_eq!(
        param(&all_params(&requests_to(&server, info)[0]), "id").as_deref(),
        Some("art")
    );
    let calls = requests_to(&server, SEARCH3);
    assert!(
        calls
            .iter()
            .all(|r| matches!(param(&all_params(r), "musicFolderId").as_deref(), Some("1" | "2")))
    );
    cfg.options["libraryIds"] = json!(["gone"]);
    let stale = make_provider(cfg, Some("fixture"));
    assert!(stale.scan(None, &mut FakeSink::new()).await.is_err());
    assert_eq!(requests_to(&server, SEARCH3).len(), calls.len());
}

#[tokio::test]
async fn a_repeated_folder_page_cannot_finish_or_remove_anything() {
    let page = (0..500).map(|n| simple_song(&n.to_string(), "Name")).collect();
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SCAN_STATUS, scan_status_reply(false)),
        json_route(
            "/rest/getMusicFolders.view",
            ok_reply(json!({"musicFolders":{"musicFolder":{"id":1,"name":"First"}}})),
        ),
        json_route(SEARCH3, search_reply(page)),
    ])
    .await;
    let mut cfg = config(&server.url(), Some("listener"));
    cfg.options["libraryIds"] = json!(["1"]);
    let provider = make_provider(cfg, Some("fixture"));
    let mut sink = FakeSink::new();
    assert_eq!(
        provider.scan(None, &mut sink).await.unwrap_err().code,
        ErrorCode::Corrupt
    );
    assert!(sink.batches().iter().all(|batch| batch.removed.is_empty()));
    let calls = requests_to(&server, SEARCH3);
    assert_eq!(calls.len(), 2);
    assert_eq!(param(&all_params(&calls[1]), "songOffset").as_deref(), Some("500"));
}

#[tokio::test]
async fn portraits_page_song_only_credits_and_stop_repeated_pages() {
    let artists: Vec<_> = (0..500)
        .map(|n| json!({"name":format!("Solo {n}"),"coverArt":format!("image{n}")}))
        .collect();
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SEARCH3, ok_reply(json!({"searchResult3":{"artist":artists}}))),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("fixture"));
    let pictures = provider.artist_pictures().await.unwrap();
    assert_eq!(pictures["solo 499"], "image499");
    let requests = requests_to(&server, SEARCH3);
    assert_eq!(requests.len(), 2);
    assert_eq!(param(&all_params(&requests[1]), "artistOffset").as_deref(), Some("500"));
    assert_eq!(param(&all_params(&requests[0]), "songCount").as_deref(), Some("0"));
}

#[tokio::test]
async fn portraits_allow_a_single_artist_in_the_legacy_index() {
    let server = FixtureServer::start(vec![
        json_route(EXTENSIONS, extensions_reply(&[])),
        json_route(SEARCH3, ok_reply(json!({"searchResult3":{}}))),
        json_route(
            "/rest/getArtists.view",
            ok_reply(json!({"artists":{"index":{"artist":{"name":"Fable","coverArt":"key"}}}})),
        ),
    ])
    .await;
    let provider = make_provider(config(&server.url(), Some("listener")), Some("fixture"));
    assert_eq!(provider.artist_pictures().await.unwrap()["fable"], "key");
}
