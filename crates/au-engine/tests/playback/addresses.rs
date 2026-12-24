//! Addresses that are only good for a while, as some servers give them.

use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use au_contracts::engine::{PlayStatus, PlaybackIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::model::{Track, TrackVersion};
use au_contracts::platform::Private;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanSink, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_testkit::FakeRuntime;

use crate::shelf::version;
use crate::world::{NOTHING, World};

const HOUR_MS: u64 = 3_600_000;

/// Its addresses are only good for a while.
struct Hourly {
    rt: Arc<FakeRuntime>,
    good_for_ms: i64,
    given: AtomicU32,
}

impl Hourly {
    /// Has song 1, and nobody else has it.
    fn alone_has_song_1(world: &World, good_for_ms: i64) {
        world.cx().providers.put(Arc::new(Self {
            rt: world.rt.clone(),
            good_for_ms,
            given: AtomicU32::new(0),
        }));
        let there = |song: &mut Track| {
            song.versions = vec![TrackVersion {
                source: SourceId(3),
                item: "1c".into(),
                ..version(1, 1)
            }];
        };
        world.shelf.edit(1, there);
    }
}

impl MediaProvider for Hourly {
    fn source(&self) -> SourceId {
        SourceId(3)
    }
    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::empty()
    }
    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        Box::pin(ready(Err(CoreError::new(ErrorCode::Unsupported, "it does not say"))))
    }
    fn scan<'a>(
        &'a self,
        _: Option<SyncCursor>,
        _: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        Box::pin(ready(Err(CoreError::new(ErrorCode::Unsupported, "it has no list"))))
    }
    fn resolve<'a>(&'a self, item: &'a str, _: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        let nth = self.given.fetch_add(1, Ordering::Relaxed) + 1;
        Box::pin(ready(Ok(StreamSource::Http {
            url: Private::new(format!("{item} with ticket {nth}")),
            headers: Vec::new(),
            supports_range: true,
            content_length: None,
            expires_at: Some(self.rt.unix_ms() + self.good_for_ms),
            format: version(1, 1).format,
        })))
    }
}

#[test]
fn expired_address_is_resolved_again() {
    let world = World::new();
    Hourly::alone_has_song_1(&world, HOUR_MS as i64);
    world.play([1, 2]);
    assert_eq!(world.asked(), ["load 1c with ticket 1 at 0", "next 2a"]);
    world.wait(30_000);
    world.report();
    for night in 2..=6 {
        world.press(PlaybackIntent::Pause);
        world.wait(8 * HOUR_MS);
        world.press(PlaybackIntent::Play);
        world.fail(world.token(), ErrorCode::Unauthorized);
        let load = format!("load 1c with ticket {night} at 30000");
        let asked = ["pause", "play", "next nothing", "stop", load.as_str(), "next 2a"];
        assert_eq!(world.asked(), asked);
        assert_eq!(world.stands(), (PlayStatus::Playing, 1, 30_000));
    }

    // The backend may also find out while nobody listens.
    world.press(PlaybackIntent::Pause);
    world.wait(8 * HOUR_MS);
    world.fail(world.token(), ErrorCode::Unauthorized);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 30_000));
    world.asked();
    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["load 1c with ticket 7 at 30000", "next 2a"]);

    assert_eq!(world.notices(), NOTHING, "six of them, and none was a failure");
    world.press(PlaybackIntent::Next);
    assert_eq!(
        world.told(),
        ["1 begins with 1a", "1 leaves 1a, heard 30000", "2 begins with 2a"]
    );
}

#[test]
fn an_expired_preload_is_no_failure_either() {
    let world = World::new();
    Hourly::alone_has_song_1(&world, HOUR_MS as i64);
    world.play([2, 1]);
    world.wait(30_000);
    world.press(PlaybackIntent::Pause);
    world.wait(8 * HOUR_MS);
    world.fail(world.next_token(), ErrorCode::Unauthorized);
    let asked = [
        "load 2a at 0",
        "next 1c with ticket 1",
        "pause",
        "next nothing",
        "next 1c with ticket 2",
    ];
    assert_eq!(world.asked(), asked);
}

/// When the address is too old from the first moment, somebody's clock goes wrong. A new address would not help, and so
/// it would never end.
#[test]
fn a_wrong_clock_is_a_failure_like_any_other() {
    let world = World::new();
    Hourly::alone_has_song_1(&world, -1_000);
    world.play([1, 2]);
    world.fail(world.token(), ErrorCode::Unauthorized);
    assert_eq!(world.notices(), ["playback.skipped Song 1"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));
}
