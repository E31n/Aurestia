#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::provider::{MediaProvider, PlaybackReport, PlaylistWrite, ReportState};
use au_testkit::{Route, START};
use serde_json::{Value, json};

use super::{manifest, route, setup};

#[tokio::test]
async fn playlist_revisions_and_conflicts() {
    let list = json!({"id":"p", "name":"List", "items":["a","a"], "revision":"r1", "writable":true});
    let (server, plugin) = setup(
        manifest(&["playlistsRead", "playlistsWrite"]),
        vec![
            route(
                "/api/playlists",
                json!({"items":[{"id":"p", "name":"List","revision":"r1"}]}),
            ),
            route("/api/playlists/p", list),
            Route::new("/api/playlists/stale", "private text").status(412),
        ],
    )
    .await;
    let lists = plugin.playlists().await.expect("list and details");
    assert_eq!(lists[0].items, ["a", "a"]);
    assert!(lists[0].writable);
    let base = lists[0].revision.clone();
    let replaced = plugin
        .write_playlist(&PlaylistWrite::Replace {
            key: "p".into(),
            items: vec!["a".into(), "a".into()],
            base: base.clone(),
        })
        .await
        .expect("replace");
    assert_eq!(replaced, lists[0]);
    let error = plugin
        .write_playlist(&PlaylistWrite::Rename {
            key: "stale".into(),
            name: "New".into(),
            base: base.clone(),
        })
        .await
        .expect_err("conflict");
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(!error.message.contains("private"));
    let deleted = plugin
        .write_playlist(&PlaylistWrite::Delete { key: "p".into(), base })
        .await
        .expect("delete");
    assert!(!deleted.writable && deleted.items.is_empty());
    let calls = server.requests();
    assert_eq!(calls[1].method, "GET");
    assert_eq!(calls[2].target, "/api/playlists/p");
    assert_eq!(calls[3].method, "PUT");
    assert_eq!(calls[4].method, "PUT");
    assert_eq!(calls[5].method, "DELETE");
    for call in &calls[3..] {
        assert_eq!(call.header("if-match"), Some("r1"));
    }
    assert_eq!(
        serde_json::from_slice::<Value>(&calls[3].body).expect("replace"),
        json!({"items":["a","a"]})
    );
    assert_eq!(
        serde_json::from_slice::<Value>(&calls[4].body).expect("rename"),
        json!({"name":"New"})
    );
}

#[tokio::test]
async fn create_and_read_only() {
    let list = json!({"id":"p","name":"List","items":["a"],"revision":"r1","writable":true});
    let create = PlaylistWrite::Create {
        name: "List".into(),
        items: vec!["a".into()],
    };
    let (server, plugin) = setup(
        manifest(&["playlistsWrite"]),
        vec![route("/api/playlists", list.clone())],
    )
    .await;
    assert_eq!(plugin.write_playlist(&create).await.expect("create").key, "p");
    let calls = server.requests();
    assert_eq!(calls[1].method, "POST");
    assert_eq!(calls[1].header("if-match"), None);
    assert_eq!(
        serde_json::from_slice::<Value>(&calls[1].body).expect("create"),
        json!({"name":"List","items":["a"]})
    );
    let (server, plugin) = setup(
        manifest(&["playlistsRead"]),
        vec![route("/api/playlists", json!({"items":[list]}))],
    )
    .await;
    assert!(!plugin.playlists().await.expect("read")[0].writable);
    assert_eq!(
        plugin.write_playlist(&create).await.expect_err("read only").code,
        ErrorCode::Unsupported
    );
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test]
async fn likes_and_playback_states() {
    let (server, plugin) = setup(
        manifest(&["likes", "report"]),
        vec![
            Route::new("/api/likes/song", "").status(204),
            Route::new("/api/report", "").status(204),
        ],
    )
    .await;
    plugin.set_liked("song", true).await.expect("like");
    plugin.set_liked("song", false).await.expect("unlike");
    let states = [
        ReportState::Started,
        ReportState::Progress,
        ReportState::Paused,
        ReportState::Stopped,
        ReportState::Scrobble,
    ];
    for state in states {
        plugin
            .report(&PlaybackReport {
                item: "song".into(),
                state,
                position_ms: 5000,
                started_at: START,
                rate: 1.0,
            })
            .await
            .expect("report");
    }
    let calls = server.requests();
    assert_eq!(calls[1].method, "PUT");
    assert_eq!(calls[2].method, "DELETE");
    assert_eq!(calls.len(), 8);
    for (call, state) in calls[3..]
        .iter()
        .zip(["started", "progress", "paused", "stopped", "scrobble"])
    {
        assert_eq!(call.method, "POST");
        assert_eq!(
            serde_json::from_slice::<Value>(&call.body).expect("report"),
            json!({"id":"song","state":state,"positionMs":5000,"startedAt":START})
        );
    }
}
