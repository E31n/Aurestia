#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::lyrics::{LyricsFormat, LyricsLayer};
use au_contracts::model::Codec;
use au_contracts::provider::MediaProvider;
use au_testkit::Route;
use serde_json::json;

use super::{manifest, route, setup};

#[tokio::test]
async fn video_metadata_is_for_interactive_search_only() {
    let (server, plugin) = setup(
        manifest(&["search", "videoSearch"]),
        vec![route(
            "/api/search",
            json!({"items":[{"id":"s","title":"Song"},{"id":"v","title":"Talk","video":true}]}),
        )],
    )
    .await;
    let live = plugin.search_live("test", 5).await.unwrap();
    assert_eq!(live.len(), 2);
    assert!(!live[0].video);
    assert!(live[1].video);
    assert_eq!(live[1].track.item, "v");
    assert!(live[1].track.genres.is_empty());
    assert_eq!(plugin.search("test", 5).await.unwrap().len(), 1);
    assert!(server.requests().last().unwrap().target.contains("songsOnly=1"));
}

#[tokio::test]
async fn catalog_maps_tracks_and_caps_results() {
    let track = json!({
        "id":"a/b", "title":"Song", "artists":["Artist"], "album":"Album", "discNo":1,
        "trackNo":3, "year":2024, "genres":["Folk"], "durationMs":201000, "codec":"opus",
        "bitrateKbps":160, "liked":false, "rating":0, "playCount":0, "unknown":true
    });
    let (server, plugin) = setup(
        manifest(&["search", "similar", "lyrics"]),
        vec![
            route("/api/tracks/a%2Fb", track.clone()),
            route("/api/albums/album", json!({"tracks":[track]})),
            route("/api/artists/artist", json!({"tracks":[track]})),
            route(
                "/api/search",
                json!({"items":[track, {"id":"b","title":"B"}],"cursor":"more"}),
            ),
            route(
                "/api/similar/a%2Fb",
                json!({"items":[{"id":"b","score":0.91},{"id":"c","score":0.3}]}),
            ),
            route(
                "/api/lyrics/a%2Fb",
                json!({"items":[{"format":"lrc","layer":"main","lang":"ja","body":"[00:01]A\n[00:02]B"}]}),
            ),
        ],
    )
    .await;
    let song = plugin.track("a/b").await.expect("track");
    assert_eq!(song.item, "a/b");
    assert_eq!(song.format.codec, Codec::Opus);
    assert_eq!(song.duration_ms, 201000);
    assert_eq!(song.artists, ["Artist"]);
    assert_eq!(song.liked, Some(false));
    assert_eq!(song.rating, Some(0));
    assert_eq!(song.play_count, Some(0));
    assert_eq!(song.compilation, None);
    assert_eq!(plugin.album("album").await.expect("album"), std::slice::from_ref(&song));
    assert_eq!(
        plugin.artist("artist").await.expect("artist"),
        std::slice::from_ref(&song)
    );
    assert_eq!(plugin.search("a&b", 1).await.expect("search"), [song]);
    assert!(plugin.search("unused", 0).await.expect("zero").is_empty());
    let similar = plugin.similar("a/b", 1).await.expect("similar");
    assert_eq!(similar.len(), 1);
    assert_eq!(similar[0].item, "b");
    assert_eq!(similar[0].score, 0.91);
    let lyrics = plugin.lyrics("a/b").await.expect("lyrics");
    assert_eq!(lyrics[0].format, LyricsFormat::Lrc);
    assert_eq!(lyrics[0].layer, LyricsLayer::Main);
    assert_eq!(lyrics[0].lang.as_deref(), Some("ja"));
    assert_eq!(lyrics[0].body, "[00:01]A\n[00:02]B");
    let calls = server.requests();
    assert_eq!(calls[4].target, "/api/search?q=a%26b&limit=1&cursor=");
    assert_eq!(calls[5].target, "/api/similar/a%2Fb?limit=1");
}

#[tokio::test]
async fn covers_are_checked_at_lookup_and_fetch() {
    let (server, plugin) = setup(
        manifest(&[]),
        vec![
            route(
                "/api/tracks/bad",
                json!({"id":"bad","title":"B","coverUrl":"http://other.invalid/pic"}),
            ),
            Route::new("/image", vec![1, 2, 3]).kind("image/jpeg"),
        ],
    )
    .await;
    assert_eq!(
        plugin.track("bad").await.expect_err("unsafe cover").code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        plugin
            .cover("http://other.invalid/pic", 128)
            .await
            .expect_err("unsafe URL")
            .code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        plugin
            .cover(&format!("{}/image", server.url()), 128)
            .await
            .expect("cover"),
        [1, 2, 3]
    );
    assert_eq!(server.requests().len(), 3);
}
