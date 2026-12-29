use super::*;
use au_contracts::engine::{Intent, PlaybackSlice, Query, QueryResult, SettingKey, SettingsIntent};
use au_contracts::platform::{Dirs, crossing};
use au_contracts::widget::WidgetFrame;
use au_testkit::{FakeAudio, FakeEngine};
use serde_json::Value;

#[test]
fn every_contract_type_crosses() {
    // The JVM test decodes every nested type independently from the same fixtures.
    let data: Value = serde_json::from_str(include_str!("../../au-contracts/tests/golden/engine.json")).unwrap();
    macro_rules! round_trip {
        ($ty:ident) => {
            for json in data[stringify!($ty)].as_array().unwrap() {
                let item: $ty = serde_json::from_value(json.clone()).unwrap();
                assert_eq!(&crossing(|| serde_json::to_value(item)).unwrap(), json);
            }
        };
    }
    round_trip!(Intent);
    round_trip!(Query);
    round_trip!(QueryResult);
    round_trip!(PlaybackSlice);
}

#[tokio::test]
async fn slice_updates_are_conflated() {
    let engine = FakeEngine::new();
    let subscription = subscription::subscribe(engine.as_ref(), "playback", None).unwrap();
    for play in 1..=1000 {
        engine.set_playback(PlaybackSlice {
            play,
            ..Default::default()
        });
    }
    let last = subscription.changed().await.unwrap().unwrap();
    assert_eq!(serde_json::from_str::<PlaybackSlice>(&last).unwrap().play, 1000);
    engine.set_frame(
        "tile",
        WidgetFrame {
            revision: 42,
            ..Default::default()
        },
    );
    let tile = subscription::subscribe(engine.as_ref(), "frame", Some("tile")).unwrap();
    assert_eq!(
        serde_json::from_str::<WidgetFrame>(&tile.initial()).unwrap().revision,
        42
    );
}

#[tokio::test]
async fn query_cancel_cancels_rust() {
    let rt = TokioRuntime::new().unwrap();
    let (send, mut started) = oneshot::channel();
    let (dropped, wait) = oneshot::channel::<()>();
    {
        let running = run(rt.as_ref(), async move {
            let _ = send.send(());
            std::future::pending::<()>().await;
            drop(dropped);
        });
        tokio::select! {
            result = &mut started => result.unwrap(),
            _ = running => panic!("pending query returned"),
        }
    }
    assert!(wait.await.is_err());
}

struct TestDevice(String);
impl Device for TestDevice {
    fn name(&self) -> String {
        "phone".into()
    }
    fn folders(&self) -> String {
        self.0.clone()
    }
    fn utc_offset(&self, _: i64) -> i32 {
        0
    }
    fn secret(&self, _: String) -> Option<String> {
        Some("null".into())
    }
    fn save(&self, _: String, _: Option<String>) -> bool {
        true
    }
    fn chosen(&self, _: String, _: i64) -> Option<Vec<u8>> {
        None
    }
    fn scan_music(&self, _: Vec<String>, _: Arc<MusicSink>) -> Option<String> {
        None
    }
    fn music_cover(&self, _: String) -> Option<Vec<u8>> {
        None
    }
}

#[tokio::test]
async fn process_death_and_return() {
    let root = std::env::temp_dir().join(format!(
        "au-bridge-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir(&root).unwrap();
    let dirs = Dirs {
        data: root.to_string_lossy().into_owned(),
        cache: root.join("cache").to_string_lossy().into_owned(),
        logs: root.join("logs").to_string_lossy().into_owned(),
    };
    for first in [true, false] {
        let _lock = reserve(&root).unwrap();
        assert_eq!(reserve(&root).unwrap_err().code, ErrorCode::Conflict);
        let device = TestDevice(serde_json::to_string(&dirs).unwrap());
        let phone = Phone::new(Box::new(device), r#""offline""#, "null").unwrap();
        let rt = TokioRuntime::new().unwrap();
        let engine = android(phone, FakeAudio::new(rt.clone()), rt).await.unwrap();
        if first {
            engine.dispatch(Intent::Settings(SettingsIntent::Set {
                key: SettingKey::PlaybackAutoplay,
                value: Value::Bool(true),
            }));
        } else {
            assert!(engine.slices().settings.borrow().autoplay());
        }
        engine.shutdown().await;
    }
    // Keep the restart above immediate. Only cleanup can wait for Windows
    // to release SQLite handles as the background runtime exits.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
    loop {
        match std::fs::remove_dir_all(&root) {
            Ok(()) => break,
            Err(err) if cfg!(windows) && err.raw_os_error() == Some(32) && std::time::Instant::now() < deadline => {
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
            Err(err) => panic!("profile cleanup failed after shutdown: {err}"),
        }
    }
}
