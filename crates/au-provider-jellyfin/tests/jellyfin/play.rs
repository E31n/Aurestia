//! Streams, covers, search and the one method Jellyfin cannot answer.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::provider::{Capabilities, Header, MediaProvider, StreamRequest, StreamSource};
use au_net::http::Method;
use serde_json::{Value, json};
use url::Url;

use crate::support::{Answer, TOKEN, fake_net, music_views, page, query_of, token_header, token_provider};

struct Http {
    url: Url,
    headers: Vec<Header>,
    supports_range: bool,
    content_length: Option<u64>,
    expires_at: Option<i64>,
    format: AudioFormat,
}

fn http_source(source: StreamSource) -> Http {
    match source {
        StreamSource::Http {
            url,
            headers,
            supports_range,
            content_length,
            expires_at,
            format,
        } => Http {
            url: Url::parse(url.expose()).expect("the stream address is a URL"),
            headers,
            supports_range,
            content_length,
            expires_at,
            format,
        },
        _ => panic!("expected an HTTP stream"),
    }
}

fn stream_item() -> Value {
    json!({
        "Id": "track-1",
        "Name": "Invented Song",
        "Container": "flac",
        "RunTimeTicks": 245_000_i64 * 10_000,
        "MediaSources": [{
            "Id": "source-1",
            "Container": "flac",
            "Size": 20_000_000_i64,
            "Bitrate": 1_000_000,
            "MediaStreams": [{
                "Type": "Audio",
                "Codec": "flac",
                "BitRate": 1_000_000,
                "SampleRate": 44_100,
                "BitDepth": 16,
                "Channels": 2,
            }],
            "SupportsDirectPlay": true,
            "SupportsDirectStream": true,
            "SupportsTranscoding": true,
        }],
    })
}

#[test]
fn stream_request() {
    let item = stream_item();
    let (rt, fake, net) = fake_net(move |seen| match seen.path() {
        "/Items/track-1" => Answer::json(item.clone()),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    let expected_auth = token_header(TOKEN);

    let request = StreamRequest {
        max_kbps: None,
        accept: Vec::new(),
        start_ms: 0,
    };
    let direct = http_source(rt.block_on(provider.resolve("track-1", &request)).expect("direct"));
    assert_eq!(direct.url.path(), "/Audio/track-1/stream");
    let query = query_of(&direct.url);
    assert_eq!(query.get("static").map(String::as_str), Some("true"));
    assert_eq!(query.get("mediaSourceId").map(String::as_str), Some("source-1"));
    assert_eq!(query.get("deviceId").map(String::as_str), Some("aurestia-device-1"));
    for absent in ["audioCodec", "audioBitRate", "startTimeTicks", "api_key"] {
        assert!(!query.contains_key(absent), "direct stream must not ask for {absent}");
    }
    assert_eq!(direct.headers.len(), 1);
    assert_eq!(direct.headers[0].name, "Authorization");
    assert_eq!(direct.headers[0].value.expose(), expected_auth.as_str());
    assert!(!format!("{:?}", direct.headers).contains(TOKEN));
    assert!(direct.supports_range);
    assert_eq!(direct.content_length, Some(20_000_000));
    assert_eq!(direct.expires_at, None);
    assert_eq!(
        direct.format,
        AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(44_100),
            bit_depth: Some(16),
            channels: Some(2),
            bitrate_kbps: Some(1_000),
        }
    );

    let seen = fake.seen();
    let details: Vec<&crate::support::Seen> = seen
        .iter()
        .filter(|request| request.path() == "/Items/track-1")
        .collect();
    assert_eq!(details.len(), 1);
    assert_eq!(details[0].method, Method::Get);
    assert_eq!(details[0].query("userId").as_deref(), Some("user-1"));
    assert_eq!(details[0].query("fields").as_deref(), Some("MediaSources"));
    assert_eq!(details[0].header("authorization"), Some(expected_auth.as_str()));

    let request = StreamRequest {
        max_kbps: Some(192),
        accept: vec![Codec::Opus],
        start_ms: 30_000,
    };
    let transcoded = http_source(rt.block_on(provider.resolve("track-1", &request)).expect("transcode"));
    assert_eq!(transcoded.url.path(), "/Audio/track-1/stream");
    let query = query_of(&transcoded.url);
    assert_eq!(query.get("container").map(String::as_str), Some("opus"));
    assert_eq!(query.get("audioCodec").map(String::as_str), Some("opus"));
    assert_eq!(query.get("audioBitRate").map(String::as_str), Some("192000"));
    assert_eq!(query.get("startTimeTicks").map(String::as_str), Some("300000000"));
    assert_eq!(query.get("mediaSourceId").map(String::as_str), Some("source-1"));
    assert_eq!(query.get("deviceId").map(String::as_str), Some("aurestia-device-1"));
    assert_eq!(query.get("enableAutoStreamCopy").map(String::as_str), Some("false"));
    assert!(!query.contains_key("static"));
    assert!(!query.contains_key("api_key"));
    assert!(!transcoded.supports_range);
    assert_eq!(transcoded.content_length, None);
    assert_eq!(transcoded.expires_at, None);
    assert_eq!(
        transcoded.format,
        AudioFormat {
            codec: Codec::Opus,
            sample_rate_hz: None,
            bit_depth: None,
            channels: Some(2),
            bitrate_kbps: Some(192),
        }
    );
    assert_eq!(transcoded.headers.len(), 1);
    assert_eq!(transcoded.headers[0].value.expose(), expected_auth.as_str());

    let request = StreamRequest {
        max_kbps: Some(128),
        accept: vec![Codec::Mp3],
        start_ms: 0,
    };
    let mp3 = http_source(rt.block_on(provider.resolve("track-1", &request)).expect("mp3"));
    let query = query_of(&mp3.url);
    assert_eq!(query.get("container").map(String::as_str), Some("mp3"));
    assert_eq!(query.get("audioCodec").map(String::as_str), Some("mp3"));
    assert_eq!(query.get("audioBitRate").map(String::as_str), Some("128000"));
    assert!(!query.contains_key("startTimeTicks"));
    assert_eq!(mp3.format.codec, Codec::Mp3);
    assert_eq!(mp3.format.bitrate_kbps, Some(128));

    let request = StreamRequest {
        max_kbps: Some(1_000),
        accept: vec![Codec::Flac],
        start_ms: 0,
    };
    let fits = http_source(rt.block_on(provider.resolve("track-1", &request)).expect("cap"));
    let query = query_of(&fits.url);
    assert_eq!(query.get("static").map(String::as_str), Some("true"));
    assert!(fits.supports_range);
}

#[test]
fn covers_and_search() {
    let found_item = json!({
        "Id": "track-s",
        "Name": "Found Invented Song",
        "Artists": ["Invented Artist"],
        "RunTimeTicks": 60_000_i64 * 10_000,
        "Container": "flac",
    });
    let (rt, fake, net) = fake_net(move |seen| match seen.path() {
        "/UserViews" => Answer::json(music_views()),
        "/Items" => {
            if seen.query("parentId").as_deref() != Some("view-music") {
                return Answer::status(404, Vec::new());
            }
            Answer::json(page(vec![found_item.clone()]))
        }
        "/Items/album-1/Images/Primary" => Answer::status(200, vec![0x89, b'P', b'N', b'G', 1, 2, 3]),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    let expected_auth = token_header(TOKEN);

    let image = rt.block_on(provider.cover("album-1", 256)).expect("cover");
    assert_eq!(image, vec![0x89, b'P', b'N', b'G', 1, 2, 3]);
    let seen = fake.seen();
    let cover_request = seen
        .iter()
        .find(|request| request.path() == "/Items/album-1/Images/Primary")
        .expect("cover request");
    assert_eq!(cover_request.method, Method::Get);
    assert_eq!(cover_request.query("maxWidth").as_deref(), Some("256"));
    assert_eq!(cover_request.query("maxHeight").as_deref(), Some("256"));
    assert_eq!(cover_request.header("authorization"), Some(expected_auth.as_str()));

    let before = fake.seen().len();
    let missing = rt.block_on(provider.cover("  ", 256)).expect_err("empty cover key");
    assert_eq!(missing.code, ErrorCode::NotFound);
    assert_eq!(fake.seen().len(), before, "an empty key makes no request");

    let found = rt.block_on(provider.search("Invented", 10)).expect("search");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].item, "track-s");
    assert_eq!(found[0].title, "Found Invented Song");
    let seen = fake.seen();
    let search_request = seen
        .iter()
        .rfind(|request| request.path() == "/Items")
        .expect("search request");
    assert_eq!(search_request.query("searchTerm").as_deref(), Some("Invented"));
    assert_eq!(search_request.query("parentId").as_deref(), Some("view-music"));
    assert_eq!(search_request.query("includeItemTypes").as_deref(), Some("Audio"));
    assert_eq!(search_request.query("recursive").as_deref(), Some("true"));
    assert_eq!(search_request.query("limit").as_deref(), Some("10"));
    assert_eq!(search_request.query("enableUserData").as_deref(), Some("true"));
    let fields = search_request.query("fields").expect("search fields");
    assert!(fields.contains("MediaSources"));
    assert_eq!(search_request.header("authorization"), Some(expected_auth.as_str()));

    let before = fake.seen().len();
    let none = rt.block_on(provider.search("Invented", 0)).expect("empty limit");
    assert!(none.is_empty());
    assert_eq!(fake.seen().len(), before);
}

#[test]
fn ratings_are_unsupported() {
    let (rt, fake, net) = fake_net(|_| Answer::status(500, Vec::new()));
    let provider = token_provider(net, rt.clone());
    assert!(!provider.capabilities().contains(Capabilities::RATINGS));
    for rating in [Some(3), Some(0), None] {
        let error = rt
            .block_on(provider.set_rating("track-1", rating))
            .expect_err("ratings");
        assert_eq!(error.code, ErrorCode::Unsupported);
    }
    assert!(fake.seen().is_empty(), "ratings make no request");
}

#[test]
fn artist_directory_pages_primary_images_separately() {
    let (rt, fake, net) = fake_net(move |seen| match seen.path() {
        "/Artists" => {
            assert_eq!(seen.query("enableImageTypes").as_deref(), Some("Primary"));
            let items = if seen.query("startIndex").as_deref() == Some("0") {
                json!([{"Name":"No art","Id":"a"},{"Name":"Port","Id":"b","ImageTags":{"Primary":"tag"}}])
            } else {
                json!([{"Name":"Side","Id":"c","ImageTags":{"Primary":"tag"}}])
            };
            Answer::json(json!({"Items":items,"TotalRecordCount":3}))
        }
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    let pictures = rt.block_on(provider.artist_pictures()).unwrap();
    assert_eq!(pictures.len(), 2);
    assert_eq!(pictures["port"], "b");
    assert_eq!(pictures["side"], "c");
    assert_eq!(fake.seen().iter().filter(|r| r.path() == "/Artists").count(), 2);
}
