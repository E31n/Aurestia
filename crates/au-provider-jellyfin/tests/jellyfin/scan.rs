//! What a scan finds, maps and reports as gone.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::sync::Arc;

use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::{MediaProvider, RemoteTrack};
use au_net::http::Net;
use au_testkit::{FakeRuntime, FakeSink, START};
use serde_json::{Value, json};

use crate::support::{
    Answer, FakeJellyfin, Seen, TOKEN, fake_net, music_views, net_with, page, token_header, token_provider,
};

struct Library {
    current: Vec<Value>,
    changed: Vec<Value>,
    user_changed: Vec<Value>,
}

fn scanner(rt: Arc<FakeRuntime>, library: Library) -> (Arc<FakeJellyfin>, Arc<Net>) {
    let fake = FakeJellyfin::new(move |seen| match seen.path() {
        "/UserViews" => Answer::json(music_views()),
        "/Items" => {
            if seen.query("parentId").as_deref() != Some("view-music") {
                return Answer::status(404, Vec::new());
            }
            if seen.query("minDateLastSaved").is_some() {
                Answer::json(page(library.changed.clone()))
            } else if seen.query("minDateLastSavedForUser").is_some() {
                Answer::json(page(library.user_changed.clone()))
            } else {
                Answer::json(page(library.current.clone()))
            }
        }
        _ => Answer::status(404, Vec::new()),
    });
    let net = net_with(fake.clone(), rt);
    (fake, net)
}

fn basic_item(id: &str, name: &str) -> Value {
    json!({
        "Id": id,
        "Name": name,
        "Artists": ["Invented Artist"],
        "RunTimeTicks": 120_000_i64 * 10_000,
        "Container": "flac",
    })
}

#[test]
fn selected_views_scope_scans_search_pictures_and_bios() {
    let (rt, _, net) = fake_net(|request| {
        if request.path() == "/UserViews" {
            return Answer::json(page(vec![
                json!({"Id":"first","Name":"First","CollectionType":"music"}),
                json!({"Id":"other","Name":"Other","CollectionType":"music"}),
                json!({"Id":"film","Name":"Film","CollectionType":"movies"}),
            ]));
        }
        assert_eq!(request.query("parentId").as_deref(), Some("first"));
        match request.path() {
            "/Items" => Answer::json(page(vec![basic_item("one", "One")])),
            "/Artists" => Answer::json(page(vec![
                json!({"Id":"two","Name":"Another","Overview":"Wrong artist"}),
                json!({"Id":"art","Name":"Fable","ImageTags":{"Primary":"a"},"Overview":"<b>From here</b>"}),
            ])),
            _ => panic!("unexpected request"),
        }
    });
    let mut cfg = crate::support::config();
    cfg.options["libraryIds"] = json!(["first"]);
    let provider = au_provider_jellyfin::JellyfinProvider::with_token(
        cfg,
        au_contracts::platform::Secret::new(TOKEN),
        net,
        rt.clone(),
    )
    .unwrap();
    assert_eq!(rt.block_on(provider.libraries()).unwrap().len(), 2);
    let mut sink = FakeSink::new();
    rt.block_on(provider.scan(None, &mut sink)).unwrap();
    assert_eq!(sink.batches()[0].upserts[0].item, "one");
    assert_eq!(rt.block_on(provider.search("one", 10)).unwrap().len(), 1);
    assert_eq!(rt.block_on(provider.artist_pictures()).unwrap()["fable"], "art");
    assert_eq!(
        rt.block_on(provider.artist_bio("Fable")).unwrap().as_deref(),
        Some("From here")
    );
    assert_eq!(rt.block_on(provider.artist_bio("Missing")).unwrap(), None);
}

#[test]
fn stale_view_selection_cannot_fall_back_to_all_music() {
    let (rt, fake, net) = fake_net(|seen| {
        assert_eq!(seen.path(), "/UserViews");
        Answer::json(music_views())
    });
    let mut cfg = crate::support::config();
    cfg.options["libraryIds"] = json!(["view-music", "gone"]);
    let provider = au_provider_jellyfin::JellyfinProvider::with_token(
        cfg,
        au_contracts::platform::Secret::new(TOKEN),
        net,
        rt.clone(),
    )
    .unwrap();
    let mut sink = FakeSink::new();
    assert!(rt.block_on(provider.scan(None, &mut sink)).is_err());
    assert!(sink.batches().is_empty());
    assert!(rt.block_on(provider.search("one", 10)).is_err());
    assert!(rt.block_on(provider.artist_pictures()).is_err());
    assert!(rt.block_on(provider.artist_bio("Fable")).is_err());
    assert_eq!(fake.seen().len(), 4);
}

#[test]
fn incremental_scan() {
    let rt = FakeRuntime::new();

    let initial = Library {
        current: vec![
            basic_item("track-a", "Track A"),
            basic_item("track-b", "Track B"),
            basic_item("track-d", "Track D"),
        ],
        changed: Vec::new(),
        user_changed: Vec::new(),
    };
    let (fake_a, net_a) = scanner(rt.clone(), initial);
    let provider_a = token_provider(net_a, rt.clone());
    let mut sink = FakeSink::new();
    let cursor = rt.block_on(provider_a.scan(None, &mut sink)).expect("full scan");
    assert_eq!(cursor.0, "2026-01-01T00:00:00Z");
    assert_eq!(sink.batches().len(), 1, "one page is one batch");
    assert_eq!(sink.batches()[0].upserts.len(), 3);
    assert!(sink.batches()[0].removed.is_empty());
    assert!(sink.seen().is_empty());
    let first_requests = fake_a.seen();
    assert!(
        first_requests
            .iter()
            .all(|request| request.path() != "/Items" || request.query("minDateLastSaved").is_none())
    );

    rt.advance_ms(60_000);
    let renamed = json!({
        "Id": "track-a",
        "Name": "Track A Renamed",
        "Artists": ["Invented Artist"],
        "RunTimeTicks": 120_000_i64 * 10_000,
        "Container": "flac",
    });
    let added = json!({
        "Id": "track-c",
        "Name": "Track C",
        "Artists": ["Invented Artist"],
        "RunTimeTicks": 90_000_i64 * 10_000,
        "Container": "mp3",
    });
    let later = Library {
        current: vec![
            renamed.clone(),
            added.clone(),
            json!({ "Id": "track-d", "Name": "Track D" }),
        ],
        changed: vec![renamed, added],
        user_changed: Vec::new(),
    };
    let (fake_b, net_b) = scanner(rt.clone(), later);
    let provider_b = token_provider(net_b, rt.clone());
    let cursor2 = rt
        .block_on(provider_b.scan(Some(cursor.clone()), &mut sink))
        .expect("incremental scan");
    assert_eq!(cursor2.0, "2026-01-01T00:01:00Z");

    let seen = fake_b.seen();
    let items: Vec<&Seen> = seen.iter().filter(|request| request.path() == "/Items").collect();
    assert_eq!(
        items.len(),
        3,
        "one request for current ids, one for saved metadata and one for user data"
    );
    for request in &items {
        assert_eq!(request.query("parentId").as_deref(), Some("view-music"));
        assert_eq!(request.query("includeItemTypes").as_deref(), Some("Audio"));
        assert_eq!(request.query("recursive").as_deref(), Some("true"));
        assert_eq!(request.query("userId").as_deref(), Some("user-1"));
        let expected = token_header(TOKEN);
        assert_eq!(request.header("authorization"), Some(expected.as_str()));
    }
    assert!(items[0].query("minDateLastSaved").is_none());
    assert!(items[0].query("minDateLastSavedForUser").is_none());
    assert_eq!(items[0].query("enableUserData").as_deref(), Some("false"));
    assert_eq!(items[1].query("minDateLastSaved").as_deref(), Some(cursor.0.as_str()));
    assert!(items[1].query("minDateLastSavedForUser").is_none());
    assert_eq!(items[1].query("enableUserData").as_deref(), Some("true"));
    let fields = items[1].query("fields").expect("fields for changes");
    assert!(fields.contains("MediaSources"));
    assert!(items[2].query("minDateLastSaved").is_none());
    assert_eq!(
        items[2].query("minDateLastSavedForUser").as_deref(),
        Some(cursor.0.as_str())
    );
    assert_eq!(items[2].query("enableUserData").as_deref(), Some("true"));
    assert!(
        seen.iter()
            .all(|request| request.query("parentId").as_deref() != Some("view-movies"))
    );

    let later_batches = &sink.batches()[1..];
    let upserts: Vec<&RemoteTrack> = later_batches.iter().flat_map(|batch| batch.upserts.iter()).collect();
    let mut upsert_ids: Vec<&str> = upserts.iter().map(|track| track.item.as_str()).collect();
    upsert_ids.sort_unstable();
    assert_eq!(upsert_ids, vec!["track-a", "track-c"]);
    let renamed_track = upserts
        .iter()
        .find(|track| track.item == "track-a")
        .expect("renamed track");
    assert_eq!(renamed_track.title, "Track A Renamed");
    let removed: Vec<&str> = later_batches
        .iter()
        .flat_map(|batch| batch.removed.iter().map(String::as_str))
        .collect();
    assert_eq!(removed, vec!["track-b"]);
    assert_eq!(
        sink.seen().iter().map(String::as_str).collect::<Vec<_>>(),
        vec!["track-d"]
    );
}

#[test]
fn incremental_scan_finds_user_changes() {
    let rt = FakeRuntime::new();
    let (fake_first, net_first) = scanner(
        rt.clone(),
        Library {
            current: vec![
                basic_item("track-a", "Track A"),
                basic_item("track-b", "Track B"),
                basic_item("track-c", "Track C"),
            ],
            changed: Vec::new(),
            user_changed: Vec::new(),
        },
    );
    let provider_first = token_provider(net_first, rt.clone());
    let mut sink = FakeSink::new();
    let cursor = rt.block_on(provider_first.scan(None, &mut sink)).expect("full scan");
    assert_eq!(
        fake_first
            .seen()
            .iter()
            .filter(|request| request.path() == "/Items")
            .count(),
        1
    );

    rt.advance_ms(60_000);
    let mut renamed = basic_item("track-a", "Track A Renamed");
    renamed["UserData"] = json!({ "IsFavorite": true, "PlayCount": 3 });
    let mut never_liked = basic_item("track-b", "Track B");
    never_liked["UserData"] = json!({ "IsFavorite": false, "PlayCount": 0 });
    let mut liked_later = basic_item("track-c", "Track C");
    liked_later["UserData"] = json!({ "IsFavorite": true, "PlayCount": 1 });
    let (fake_later, net_later) = scanner(
        rt.clone(),
        Library {
            current: vec![
                basic_item("track-a", "Track A Renamed"),
                basic_item("track-b", "Track B"),
                basic_item("track-c", "Track C"),
            ],
            changed: vec![renamed.clone(), never_liked],
            user_changed: vec![renamed, liked_later],
        },
    );
    let provider_later = token_provider(net_later, rt.clone());
    let before = sink.batches().len();
    let cursor2 = rt
        .block_on(provider_later.scan(Some(cursor.clone()), &mut sink))
        .expect("incremental scan");
    assert_eq!(cursor2.0, "2026-01-01T00:01:00Z");

    let seen = fake_later.seen();
    let items: Vec<&Seen> = seen.iter().filter(|request| request.path() == "/Items").collect();
    assert_eq!(items.len(), 3);
    assert_eq!(items[1].query("minDateLastSaved").as_deref(), Some(cursor.0.as_str()));
    assert_eq!(
        items[2].query("minDateLastSavedForUser").as_deref(),
        Some(cursor.0.as_str())
    );
    assert!(items[2].query("minDateLastSaved").is_none());

    let upserts: Vec<&RemoteTrack> = sink.batches()[before..]
        .iter()
        .flat_map(|batch| batch.upserts.iter())
        .collect();
    let mut ids: Vec<&str> = upserts.iter().map(|track| track.item.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec!["track-a", "track-b", "track-c"], "each changed track once");
    let a = upserts.iter().find(|track| track.item == "track-a").expect("track-a");
    assert_eq!(a.title, "Track A Renamed");
    assert_eq!(a.liked, Some(true));
    let b = upserts.iter().find(|track| track.item == "track-b").expect("track-b");
    assert_eq!(b.liked, Some(false));
    assert_eq!(b.play_count, Some(0));
    assert_eq!(b.rating, None);
    let c = upserts.iter().find(|track| track.item == "track-c").expect("track-c");
    assert_eq!(c.liked, Some(true));
    assert_eq!(c.play_count, Some(1));
    assert!(sink.seen().is_empty());
    assert!(sink.batches()[before..].iter().all(|batch| batch.removed.is_empty()));
}

#[test]
fn maps_everything() {
    let rich = json!({
        "Id": "track-1",
        "Name": "Invented Song",
        "Artists": ["Invented Artist", "Guest Artist"],
        "AlbumArtists": [{ "Name": "Invented Album Artist", "Id": "artist-1" }],
        "Album": "Invented Album",
        "AlbumId": "album-1",
        "AlbumPrimaryImageTag": "album-tag",
        "ImageTags": { "Primary": "track-tag" },
        "ParentIndexNumber": 2,
        "IndexNumber": 7,
        "ProductionYear": 2021,
        "Genres": ["Synth", "Test"],
        "RunTimeTicks": 245_000_i64 * 10_000,
        "Container": "flac",
        "Path": "/music/Invented Album/07 - Invented Song.flac",
        "DateCreated": "2026-01-01T00:00:01.5000000Z",
        "ProviderIds": {
            "MusicBrainzTrack": "recording-1",
            "MusicBrainzAlbum": "release-1",
        },
        "NormalizationGain": -7.25,
        "MediaSources": [{
            "Id": "source-1",
            "Size": 12_345_678_i64,
            "Bitrate": 1_000_000,
            "MediaStreams": [{
                "Type": "Audio",
                "Codec": "flac",
                "BitRate": 1_000_000,
                "SampleRate": 96_000,
                "BitDepth": 24,
                "Channels": 2,
            }],
        }],
        "UserData": {
            "IsFavorite": true,
            "PlayCount": 5,
            "LastPlayedDate": "2025-12-31T23:00:00Z",
        },
    });
    let second = json!({
        "Id": "track-2",
        "Name": "Second Invented Song",
        "Artists": ["Invented Artist"],
        "AlbumId": "album-2",
        "AlbumPrimaryImageTag": "album-2-tag",
        "RunTimeTicks": 100_000_000_i64,
        "Container": "mp3",
    });
    let items = vec![rich, second];
    let (rt, fake, net) = fake_net(move |seen| match seen.path() {
        "/UserViews" => Answer::json(music_views()),
        "/Items" => Answer::json(page(items.clone())),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    let mut sink = FakeSink::new();
    let cursor = rt.block_on(provider.scan(None, &mut sink)).expect("scan");
    assert!(!cursor.0.is_empty());

    let seen = fake.seen();
    let views = seen
        .iter()
        .find(|request| request.path() == "/UserViews")
        .expect("views request");
    assert_eq!(views.query("userId").as_deref(), Some("user-1"));
    let item_requests: Vec<&Seen> = seen.iter().filter(|request| request.path() == "/Items").collect();
    assert_eq!(item_requests.len(), 1, "music libraries only");
    let request = item_requests[0];
    assert_eq!(request.query("parentId").as_deref(), Some("view-music"));
    assert_eq!(request.query("includeItemTypes").as_deref(), Some("Audio"));
    assert_eq!(request.query("recursive").as_deref(), Some("true"));
    assert_eq!(request.query("enableUserData").as_deref(), Some("true"));
    let fields = request.query("fields").expect("fields");
    for needed in ["MediaSources", "Path", "ProviderIds", "Genres"] {
        assert!(fields.split(',').any(|field| field == needed), "fields misses {needed}");
    }
    let expected = token_header(TOKEN);
    assert_eq!(request.header("authorization"), Some(expected.as_str()));

    let tracks: Vec<RemoteTrack> = sink
        .batches()
        .iter()
        .flat_map(|batch| batch.upserts.iter().cloned())
        .collect();
    assert_eq!(tracks.len(), 2);
    let track = tracks.iter().find(|track| track.item == "track-1").expect("rich track");
    assert_eq!(track.title, "Invented Song");
    assert_eq!(
        track.artists,
        vec!["Invented Artist".to_owned(), "Guest Artist".to_owned()]
    );
    assert_eq!(track.album.as_deref(), Some("Invented Album"));
    assert_eq!(track.album_artist.as_deref(), Some("Invented Album Artist"));
    assert_eq!(track.disc_no, Some(2));
    assert_eq!(track.track_no, Some(7));
    assert_eq!(track.year, Some(2021));
    assert_eq!(track.genres, vec!["Synth".to_owned(), "Test".to_owned()]);
    assert_eq!(track.duration_ms, 245_000);
    assert_eq!(
        track.format,
        AudioFormat {
            codec: Codec::Flac,
            sample_rate_hz: Some(96_000),
            bit_depth: Some(24),
            channels: Some(2),
            bitrate_kbps: Some(1_000),
        }
    );
    assert_eq!(track.size_bytes, Some(12_345_678));
    assert_eq!(
        track.path.as_deref(),
        Some("/music/Invented Album/07 - Invented Song.flac")
    );
    assert_eq!(track.cover_key.as_deref(), Some("track-1"));
    assert_eq!(track.mbid_recording.as_deref(), Some("recording-1"));
    assert_eq!(track.mbid_album.as_deref(), Some("release-1"));
    assert_eq!(
        track.gain,
        ReplayGain {
            track_db: Some(-7.25),
            track_peak: None,
            album_db: None,
            album_peak: None,
        }
    );
    assert_eq!(track.liked, Some(true));
    assert_eq!(track.rating, None);
    assert_eq!(track.play_count, Some(5));
    assert_eq!(track.last_played_at, Some(1_767_222_000_000));
    assert_eq!(track.added_at, Some(START + 1_500));
    assert_eq!(track.modified_at, None);
    assert_eq!(track.compilation, None);

    let second = tracks
        .iter()
        .find(|track| track.item == "track-2")
        .expect("second track");
    assert_eq!(second.cover_key.as_deref(), Some("album-2"));
    assert_eq!(second.duration_ms, 10_000);
    assert_eq!(second.format.codec, Codec::Mp3);
    assert!(second.album_artist.is_none());
    assert_eq!(second.liked, None);
}

#[test]
fn incomplete_listings_never_finish_a_scan() {
    for body in [
        json!({}),
        json!({"Items": [], "TotalRecordCount": 2}),
        json!({"Items": [{"Name": "No id"}]}),
        json!({"Items": [basic_item("one", "One")], "TotalRecordCount": 2}),
    ] {
        let (rt, fake, net) = fake_net(move |seen| match seen.path() {
            "/UserViews" => Answer::json(music_views()),
            "/Items" => Answer::json(body.clone()),
            _ => Answer::status(404, Vec::new()),
        });
        let provider = token_provider(net, rt.clone());
        let mut sink = FakeSink::new();
        assert!(rt.block_on(provider.scan(None, &mut sink)).is_err());
        assert!(fake.seen().len() <= 3);
        assert!(sink.batches().iter().all(|batch| batch.removed.is_empty()));
    }
}

#[test]
fn cancellation_stops_before_a_cursor() {
    let (rt, _fake, net) = fake_net(|seen| match seen.path() {
        "/UserViews" => Answer::json(music_views()),
        "/Items" => Answer::json(page(vec![basic_item("track-a", "Track A")])),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    let mut sink = FakeSink::new().cancel_after(0);
    let error = rt.block_on(provider.scan(None, &mut sink)).expect_err("cancelled");
    assert_eq!(error.code, au_contracts::error::ErrorCode::Cancelled);
    assert!(sink.batches().is_empty());
}
