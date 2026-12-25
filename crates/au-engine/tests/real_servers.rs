//! The desktop engine against a real server. Runs only where one is named: `AU_REAL_URL`, `AU_REAL_USER`,
//! `AU_REAL_PASSWORD`, and `AU_REAL_KIND` (`subsonic` or `jellyfin`).
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::sync::Arc;

use au_audio::output::NullSink;
use au_contracts::engine::{
    Intent, LibraryIntent, PlayStatus, PlayTarget, PlaylistIntent, Query, QueryResult, QueueIntent, SourceIntent,
    SourceState, Start, TrackFilter, TrackSort,
};
use au_contracts::ids::SourceId;
use au_contracts::model::SyncState;
use au_contracts::platform::Secret;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_engine::compose::desktop::{install_crypto_provider, with_keychain};
use au_platform::paths::Paths;
use au_platform::runtime::TokioRuntime;
use au_platform::secrets::MemoryKeychain;
use tokio::sync::oneshot;

#[test]
fn real_server() {
    let var = |name: &str| std::env::var(name).ok();
    let (Some(url), Some(user), Some(password)) = (var("AU_REAL_URL"), var("AU_REAL_USER"), var("AU_REAL_PASSWORD"))
    else {
        return;
    };
    let kind = match var("AU_REAL_KIND").as_deref() {
        Some("jellyfin") => SourceKind::Jellyfin,
        _ => SourceKind::Subsonic,
    };
    install_crypto_provider();
    let rt = TokioRuntime::new().expect("runtime");
    let worker: Arc<dyn Runtime> = rt.clone();
    let (done, result) = oneshot::channel();
    let _task = rt.spawn(
        "real server test",
        Box::pin(async move {
            tokio::select! {
                () = everything(worker.clone(), kind, url, user, password) => {},
                () = worker.sleep_ms(90_000) => panic!("timed out"),
            }
            drop(worker);
            done.send(()).expect("test still waiting");
        }),
    );
    result.blocking_recv().expect("test finished");
}

async fn everything(rt: Arc<dyn Runtime>, kind: SourceKind, url: String, user: String, password: String) {
    let dir = tempfile::tempdir().expect("temporary profile");
    let app = with_keychain(
        Paths::portable(dir.path()),
        rt.clone(),
        Box::new(NullSink::new(rt.clone())),
        Arc::new(MemoryKeychain::default()),
    )
    .await
    .expect("open desktop");
    let engine = &app.engine;
    let config = SourceConfig {
        id: SourceId(0),
        kind,
        name: "Real".into(),
        enabled: true,
        priority: 0,
        base_url: Some(url),
        username: Some(user),
        options: serde_json::json!({}),
    };
    let wrong = Query::TestSource {
        config: config.clone(),
        secret: Some(Secret::new("not the password")),
    };
    println!(
        "wrong password: {:?}",
        engine.query(wrong).await.map(|_| ()).map_err(|e| e.code)
    );
    let right = Query::TestSource {
        config: config.clone(),
        secret: Some(Secret::new(&password)),
    };
    match engine.query(right).await.expect("connection test") {
        QueryResult::SourceHealth(health) => println!("connected: {health:?}"),
        _ => panic!("no health"),
    }
    engine.dispatch(Intent::Source(SourceIntent::Add {
        config,
        secret: Some(Secret::new(&password)),
    }));
    let mut sources = engine.slices().sources.clone();
    let source = sources
        .wait_for(|s| {
            s.sources.first().is_some_and(|s| {
                matches!(s.state, SourceState::Failed { .. } | SourceState::NeedsLogin)
                    || s.tracks > 0 && s.state == SourceState::Idle
            })
        })
        .await
        .expect("scan")
        .sources[0]
        .clone();
    println!("source: {:?}, {} songs", source.state, source.tracks);
    assert_eq!(source.state, SourceState::Idle);

    let all = Query::Tracks {
        filter: TrackFilter::All,
        sort: TrackSort::default(),
        offset: 0,
        limit: 20,
    };
    let QueryResult::Tracks(page) = engine.query(all.clone()).await.expect("songs") else {
        panic!("no songs");
    };
    for track in &page.items {
        println!(
            "song: {} · {} ms · cover {:?} · liked {}",
            track.title, track.duration_ms, track.cover, track.state.liked
        );
    }
    let song = page.items[0].clone();
    if let Some(id) = song.cover {
        println!("cover: {:?}", engine.query(Query::Cover { id, px: 256 }).await.is_ok());
    }
    engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(vec![song.id]),
        start: Start::First,
        shuffle: None,
    }));
    let mut playback = engine.slices().playback.clone();
    playback
        .wait_for(|p| p.status == PlayStatus::Playing && p.position_ms > 2_000)
        .await
        .expect("plays");
    println!("plays");
    engine.dispatch(Intent::Library(LibraryIntent::SetLiked {
        what: PlayTarget::Tracks(vec![song.id]),
        on: !song.state.liked,
    }));
    engine.dispatch(Intent::Playlist(PlaylistIntent::Create {
        name: "From the app".into(),
        what: Some(PlayTarget::Tracks(vec![song.id])),
        source: Some(source.config.id),
    }));
    let mut synced = false;
    for _ in 0..100 {
        rt.sleep_ms(200).await;
        if let Ok(QueryResult::Playlists(lists)) = engine.query(Query::Playlists).await
            && let Some(list) = lists.iter().find(|list| list.name == "From the app")
            && list.sync == SyncState::Synced
        {
            println!("playlist: {} songs, {:?}", list.track_count, list.sync);
            synced = true;
            break;
        }
    }
    assert!(synced, "the playlist reached the server");
    // The like has its own lane.
    rt.sleep_ms(3_000).await;
    app.shutdown().await;
}
