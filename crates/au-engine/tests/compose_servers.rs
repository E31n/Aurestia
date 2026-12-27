//! The desktop engine with a folder, a Subsonic server and a plugin at once, over real sockets.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::path::Path;
use std::sync::Arc;

use au_audio::output::NullSink;
use au_contracts::engine::{
    Intent, LibraryIntent, PlayStatus, PlayTarget, Query, QueryResult, QueueIntent, SourceIntent, SourceState, Start,
    TrackFilter, TrackSort,
};
use au_contracts::ids::SourceId;
use au_contracts::model::Track;
use au_contracts::platform::Secret;
use au_contracts::provider::{Capabilities, SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_engine::compose::desktop::{Desktop, install_crypto_provider, with_keychain};
use au_platform::paths::Paths;
use au_platform::runtime::TokioRuntime;
use au_platform::secrets::MemoryKeychain;
use au_testkit::audio_files::{sine, wav};
use au_testkit::{FixtureServer, Route};
use serde_json::{Value, json};
use tokio::sync::oneshot;

fn on_runtime<F: Future<Output = ()> + Send + 'static>(test: fn(Arc<dyn Runtime>) -> F) {
    install_crypto_provider();
    // Keep the owner of the runtime outside its workers, including on a failed assertion.
    let rt = TokioRuntime::new().expect("runtime");
    let worker = rt.clone();
    let (done, result) = oneshot::channel();
    let _task = rt.spawn(
        "servers test",
        Box::pin(async move {
            tokio::select! {
                () = test(worker.clone()) => {},
                () = worker.sleep_ms(30_000) => panic!("timed out"),
            }
            drop(worker);
            done.send(()).expect("test still waiting");
        }),
    );
    result.blocking_recv().expect("servers test finished");
}

fn answer(path: &str, extra: Value) -> Route {
    let mut reply = json!({ "status": "ok", "version": "1.16.1", "type": "navidrome", "serverVersion": "0.65.0", "openSubsonic": true });
    if let (Some(reply), Value::Object(extra)) = (reply.as_object_mut(), extra) {
        reply.extend(extra);
    }
    let body = json!({ "subsonic-response": reply }).to_string();
    Route::new(&format!("/rest/{path}.view"), body).kind("application/json")
}

async fn navidrome(song: &[u8]) -> FixtureServer {
    let album = json!({
        "id": "al-1", "name": "First Light", "artist": "Meadow, Cove & Hill", "artistId": "ar-1", "songCount": 2,
        "duration": 4, "created": "2024-01-01T00:00:00Z", "year": 2024
    });
    let songs: Vec<Value> = ["Harbour", "Lantern"]
        .iter()
        .enumerate()
        .map(|(index, title)| {
            json!({
                "id": format!("s{index}"), "parent": "al-1", "isDir": false, "title": title, "album": "First Light",
                "artist": "Meadow, Cove & Hill", "track": index + 1, "size": song.len(), "contentType": "audio/wav",
                "suffix": "wav", "duration": 4, "bitRate": 800, "created": "2024-01-02T00:00:00Z", "mediaType": "song"
            })
        })
        .collect();
    let mut detail = album.clone();
    detail["song"] = songs.into();
    FixtureServer::start(vec![
        answer("getOpenSubsonicExtensions", json!({ "openSubsonicExtensions": [] })),
        answer("ping", json!({})),
        answer(
            "getScanStatus",
            json!({ "scanStatus": { "scanning": false, "count": 2 } }),
        ),
        answer("getAlbumList2", json!({ "albumList2": { "album": [album] } })),
        answer("getAlbum", json!({ "album": detail })),
        answer("getStarred2", json!({ "starred2": {} })),
        answer("getPlaylists", json!({ "playlists": { "playlist": [] } })),
        answer(
            "search3",
            json!({"searchResult3":{"artist":[
                {"name":"Meadow","coverArt":"ar-1"},{"name":"Cove","coverArt":"ar-2"},{"name":"Hill"}
            ]}}),
        )
        .delay_ms(200),
        // A one-pixel GIF. Both components can safely share a content hash.
        Route::new(
            "/rest/getCoverArt.view",
            b"GIF89a\x01\0\x01\0\x80\0\0\x42\x7f\xfa\0\0\0,\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0;".to_vec(),
        )
        .kind("image/gif"),
        answer("star", json!({})),
        answer("scrobble", json!({})),
        Route::new("/rest/stream.view", song).kind("audio/wav"),
    ])
    .await
}

fn add(kind: SourceKind, name: &str, base_url: Option<String>, options: Value) -> Intent {
    let server = kind == SourceKind::Subsonic;
    Intent::Source(SourceIntent::Add {
        config: SourceConfig {
            id: SourceId(0),
            kind,
            name: name.into(),
            enabled: true,
            priority: 0,
            base_url,
            username: server.then(|| "listener".into()),
            options,
        },
        secret: server.then(|| Secret::new("a password")),
    })
}

fn folder(path: &Path) -> Intent {
    let roots = json!({ "roots": [{ "id": "root", "path": path }] });
    add(SourceKind::Local, "Music", None, roots)
}

async fn songs(app: &Desktop) -> Vec<Track> {
    let all = Query::Tracks {
        filter: TrackFilter::All,
        sort: TrackSort::default(),
        offset: 0,
        limit: 50,
    };
    match app.engine.query(all).await {
        Ok(QueryResult::Tracks(page)) => page.items,
        other => panic!("no songs: {other:?}"),
    }
}

#[test]
fn compose_servers() {
    on_runtime(|rt| async move {
        let keychain = Arc::new(MemoryKeychain::default());
        let dir = tempfile::tempdir().expect("temporary profile");
        let paths = Paths::portable(dir.path());
        let music = dir.path().join("Music");
        std::fs::create_dir(&music).expect("music folder");
        let song = wav(&sine(440.0, 4.0, 48_000), 48_000, 1);
        for name in ["Dusk.wav", "Dawn.wav"] {
            std::fs::write(music.join(name), &song).expect("write WAV");
        }
        let server = navidrome(&song).await;
        let plugin = FixtureServer::start(vec![
            Route::new(
                "/manifest",
                json!({ "asp": 1, "name": "Radio", "auth": "none", "capabilities": ["search", "stream"], "indexable": false })
                    .to_string(),
            )
            .kind("application/json"),
        ])
        .await;

        let app = with_keychain(
            paths.clone(),
            rt.clone(),
            Box::new(NullSink::new(rt.clone())),
            keychain.clone(),
        )
        .await
        .expect("open desktop");
        app.engine.dispatch(folder(&music));
        app.engine
            .dispatch(add(SourceKind::Subsonic, "Home", Some(server.url()), json!({})));
        app.engine
            .dispatch(add(SourceKind::HttpPlugin, "Radio", Some(plugin.url()), json!({})));

        // All three are shown, and each says what it is and what it holds.
        let mut sources = app.engine.slices().sources.clone();
        let shown = sources
            .wait_for(|s| {
                let settled = s.sources.iter().all(|s| s.state == SourceState::Idle);
                let counts: Vec<u32> = s.sources.iter().map(|s| s.tracks).collect();
                settled
                    && counts == [2, 2, 0]
                    && s.sources[2].capabilities.contains(Capabilities::LIVE_SEARCH)
                    && !s.sources[2].capabilities.contains(Capabilities::INDEXABLE)
            })
            .await
            .expect("three sources")
            .clone();
        let kinds: Vec<SourceKind> = shown.sources.iter().map(|s| s.config.kind).collect();
        assert_eq!(kinds, [SourceKind::Local, SourceKind::Subsonic, SourceKind::HttpPlugin]);
        let library = songs(&app).await;
        let mut titles: Vec<&str> = library.iter().map(|track| track.title.as_str()).collect();
        titles.sort_unstable();
        assert_eq!(titles, ["Dawn", "Dusk", "Harbour", "Lantern"], "one library");

        // A song of the server plays, and a like reaches the server by itself.
        let harbour = library.iter().find(|track| track.title == "Harbour").expect("song").id;
        app.engine.dispatch(Intent::Queue(QueueIntent::Play {
            what: PlayTarget::Tracks(vec![harbour]),
            start: Start::First,
            shuffle: None,
        }));
        let mut playback = app.engine.slices().playback.clone();
        playback
            .wait_for(|p| p.status == PlayStatus::Playing && p.position_ms > 500)
            .await
            .expect("the server's song plays");
        app.engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![harbour]),
            on: true,
        }));
        while !server
            .requests()
            .iter()
            .any(|request| request.target.contains("/rest/star"))
        {
            rt.sleep_ms(20).await;
        }
        app.shutdown().await;
        drop(app);

        // After a restart everything is there before anything has been read again.
        let next = with_keychain(paths, rt.clone(), Box::new(NullSink::new(rt)), keychain.clone())
            .await
            .expect("restart");
        assert_eq!(next.engine.slices().sources.borrow().sources.len(), 3);
        let library = songs(&next).await;
        assert_eq!(library.len(), 4);
        assert!(
            library
                .iter()
                .any(|track| track.title == "Harbour" && track.state.liked)
        );
        next.shutdown().await;
    });
}

#[test]
fn a_folder_is_added_once() {
    on_runtime(|rt| async move {
        let dir = tempfile::tempdir().expect("temporary profile");
        let music = dir.path().join("Music");
        std::fs::create_dir(&music).expect("music folder");
        let song = wav(&sine(440.0, 1.0, 48_000), 48_000, 1);
        std::fs::write(music.join("Dusk.wav"), &song).expect("write WAV");
        let app = with_keychain(
            Paths::portable(dir.path()),
            rt.clone(),
            Box::new(NullSink::new(rt.clone())),
            Arc::new(MemoryKeychain::default()),
        )
        .await
        .expect("open desktop");
        app.engine.dispatch(folder(&music));
        let mut library = app.engine.slices().library.clone();
        library.wait_for(|l| l.tracks == 1).await.expect("scanned");

        // A new file is noticed without asking, adding the folder again makes no second source.
        std::fs::write(music.join("Dawn.wav"), &song).expect("write WAV");
        app.engine.dispatch(folder(&music));
        library.wait_for(|l| l.tracks == 2).await.expect("read again");
        assert_eq!(app.engine.slices().sources.borrow().sources.len(), 1);
        app.shutdown().await;
    });
}

#[test]
fn artist_credit_reaches_the_list_detail_and_cover_cache() {
    on_runtime(|rt| async move {
        let dir = tempfile::tempdir().unwrap();
        let server = navidrome(&[]).await;
        let app = with_keychain(
            Paths::portable(dir.path()),
            rt.clone(),
            Box::new(NullSink::new(rt.clone())),
            Arc::new(MemoryKeychain::default()),
        )
        .await
        .unwrap();
        app.engine
            .dispatch(add(SourceKind::Subsonic, "Home", Some(server.url()), json!({})));
        let mut library = app.engine.slices().library.clone();
        let artist = loop {
            library.changed().await.unwrap();
            let QueryResult::Artists(page) = app.engine.query(Query::Artists { offset: 0, limit: 5 }).await.unwrap()
            else {
                panic!()
            };
            if let Some(artist) = page
                .items
                .into_iter()
                .find(|a| a.name == "Meadow, Cove & Hill" && a.cover.is_some())
            {
                break artist;
            }
        };
        let QueryResult::Artist(detail) = app.engine.query(Query::Artist { id: artist.id }).await.unwrap() else {
            panic!()
        };
        assert_eq!(detail.artist.cover, artist.cover);
        let id = artist.cover.unwrap();
        let first = app.engine.query(Query::Cover { id, px: 128 }).await.unwrap();
        assert!(matches!(first, QueryResult::Cover(_)));
        assert_eq!(app.engine.query(Query::Cover { id, px: 128 }).await.unwrap(), first);
        assert_eq!(
            server
                .requests()
                .iter()
                .filter(|r| r.target.contains("getCoverArt"))
                .count(),
            2
        );
        app.shutdown().await;
    });
}
