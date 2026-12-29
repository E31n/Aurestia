//! A local library and a real session, with no sound device.
#![cfg(test)]
#![cfg(not(any(target_family = "wasm", target_os = "android")))]

use std::path::Path;
use std::sync::Arc;

use au_audio::output::NullSink;
use au_contracts::engine::{
    Intent, PlayStatus, PlayTarget, Query, QueryResult, QueueIntent, SourceIntent, SourceState, Start, SystemWarning,
};
use au_contracts::ids::SourceId;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::Runtime;
use au_engine::compose::desktop::with_keychain;
use au_platform::paths::Paths;
use au_platform::runtime::TokioRuntime;
use au_platform::secrets::MemoryKeychain;
use au_testkit::audio_files::{sine, wav};
use serde_json::json;
use tokio::sync::oneshot;

#[test]
fn compose_desktop() {
    on_runtime(play_and_restart);
}

fn on_runtime<F: Future<Output = ()> + Send + 'static>(test: fn(Arc<dyn Runtime>) -> F) {
    // Keep the owner of the runtime outside its workers, including on a failed assertion.
    let rt = TokioRuntime::new().expect("runtime");
    let worker = rt.clone();
    let (done, result) = oneshot::channel();
    let _task = rt.spawn(
        "desktop test",
        Box::pin(async move {
            tokio::select! {
                () = test(worker.clone()) => {},
                () = worker.sleep_ms(30_000) => panic!("timed out scanning, playing or restoring"),
            }
            drop(worker);
            done.send(()).expect("test still waiting");
        }),
    );
    result.blocking_recv().expect("desktop test finished");
}

fn add(folder: &Path) -> Intent {
    Intent::Source(SourceIntent::Add {
        config: SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Music".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({ "roots": [{ "id": "root", "path": folder }] }),
        },
        secret: None,
    })
}

async fn play_and_restart(rt: Arc<dyn Runtime>) {
    let keychain = Arc::new(MemoryKeychain::default());
    let dir = tempfile::tempdir().expect("temporary profile");
    let paths = Paths::portable(dir.path());
    let folder = dir.path().join("Music");
    std::fs::create_dir(&folder).expect("music folder");
    let data = wav(&sine(440.0, 8.0, 48_000), 48_000, 1);
    for index in 1..=30 {
        std::fs::write(folder.join(format!("Lantern {index:02}.wav")), &data).expect("write WAV");
    }

    let sink = NullSink::new(rt.clone());
    let app = with_keychain(paths.clone(), rt.clone(), Box::new(sink.clone()), keychain.clone())
        .await
        .expect("open desktop");
    let copy = dir.path().join("archive.sqlite");
    app.backup_database(copy.clone()).await.expect("save database copy");
    assert!(std::fs::read(&copy).unwrap().starts_with(b"SQLite format 3\0"));
    assert!(
        app.backup_database(copy).await.is_err(),
        "never overwrite an existing snapshot"
    );
    app.engine.dispatch(add(&folder));
    let mut library = app.engine.slices().library.clone();
    library
        .wait_for(|s| s.revision > 0 && s.tracks == 30 && s.total_ms > 0)
        .await
        .expect("scan published");
    let hits = app
        .engine
        .query(Query::Search {
            text: "Lantern".into(),
            limit: 40,
        })
        .await
        .expect("search");
    let QueryResult::Search(hits) = hits else {
        panic!("search did not return songs")
    };
    assert_eq!(hits.tracks.len(), 30);
    let first = hits.tracks[0].id;
    app.engine.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(hits.tracks.iter().map(|track| track.id).collect()),
        start: Start::First,
        shuffle: None,
    }));
    let mut playback = app.engine.slices().playback.clone();
    let position = playback
        .wait_for(|p| p.status == PlayStatus::Playing && p.position_ms >= 3_000)
        .await
        .expect("three seconds of playback")
        .position_ms;
    let samples = sink.recorded();
    assert!(samples.len() >= 2 * 48_000 * 2);
    assert!(samples.iter().any(|sample| sample.abs() > 0.01));
    app.shutdown().await;
    drop(app);

    let next = with_keychain(paths, rt.clone(), Box::new(NullSink::new(rt)), keychain.clone())
        .await
        .expect("restart");
    assert_eq!(next.engine.slices().library.borrow().tracks, 30);
    assert_eq!(next.engine.slices().queue.borrow().count, 30);
    let mut playback = next.engine.slices().playback.clone();
    // Desktop startup resolves the unfinished song before another scan, without a Play intent.
    let restored = playback
        .wait_for(|p| matches!(p.status, PlayStatus::Playing | PlayStatus::Failed))
        .await
        .expect("startup playback")
        .clone();
    assert_eq!(restored.status, PlayStatus::Playing);
    assert_eq!(restored.track.as_ref().map(|track| track.id), Some(first));
    assert!(
        restored.position_ms.abs_diff(position) < 500,
        "restored {} after {position}",
        restored.position_ms
    );

    let resumed = playback
        .wait_for(|p| p.status == PlayStatus::Playing && p.position_ms > restored.position_ms)
        .await
        .expect("continue")
        .clone();
    assert_eq!(resumed.track.as_ref().map(|track| track.id), Some(first));
    next.engine.dispatch(add(&folder));
    let mut sources = next.engine.slices().sources.clone();
    let sources = sources
        .wait_for(|s| s.sources.iter().all(|s| s.state == SourceState::Idle && s.tracks == 30))
        .await
        .expect("rescan")
        .clone();
    assert_eq!(sources.sources.len(), 1, "rescan must reuse the same source");
    assert_eq!(sources.sources[0].tracks, 30);
    next.shutdown().await;
}

#[test]
fn unavailable_database_still_opens() {
    on_runtime(|rt| async move {
        let dir = tempfile::tempdir().expect("temporary profile");
        let paths = Paths::portable(dir.path());
        // A directory in the file's place fails reliably, even under an administrator account.
        std::fs::create_dir_all(paths.data.join("aurestia.db")).expect("block database");
        let app = with_keychain(
            paths,
            rt.clone(),
            Box::new(NullSink::new(rt)),
            Arc::new(MemoryKeychain::default()),
        )
        .await
        .expect("open degraded");
        let system = app.engine.slices().system.borrow().clone();
        assert!(
            system
                .warnings
                .iter()
                .any(|w| matches!(w, SystemWarning::PartFailed { name } if name == "database"))
        );
        app.shutdown().await;
    });
}

#[test]
fn handed_over_files_keep_their_order_and_leave_siblings_alone() {
    on_runtime(|rt| async move {
        let dir = tempfile::tempdir().expect("temporary profile");
        let paths = Paths::portable(dir.path());
        let data = wav(&sine(440.0, 4.0, 48_000), 48_000, 1);
        let [first, second, other] = ["Dusk.wav", "Dawn.wav", "Noon.wav"].map(|name| dir.path().join(name));
        for path in [&first, &second, &other] {
            std::fs::write(path, &data).expect("write WAV");
        }
        let app = with_keychain(
            paths,
            rt.clone(),
            Box::new(NullSink::new(rt)),
            Arc::new(MemoryKeychain::default()),
        )
        .await
        .expect("open desktop");
        app.open_files(vec![first, second]).await;
        let mut queue = app.engine.slices().queue.clone();
        let opened = queue
            .wait_for(|q| q.count == 2 && q.current.is_some())
            .await
            .expect("opened files")
            .clone();
        assert_eq!(opened.current.as_ref().expect("first file").title, "Dusk");
        assert_eq!(opened.next[0].title, "Dawn");
        assert_eq!(app.engine.slices().library.borrow().tracks, 2);
        app.shutdown().await;
    });
}
