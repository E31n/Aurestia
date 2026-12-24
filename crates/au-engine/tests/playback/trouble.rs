//! When something underneath does not work.

use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use au_contracts::audio::{AudioEvent, OutputDevice, OutputKind};
use au_contracts::engine::{PlayStatus, PlaybackIntent, QueueIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::model::{Track, TrackVersion};
use au_contracts::platform::Private;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanSink, SourceKind, StreamRequest, StreamSource, SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_testkit::FakeRuntime;

use crate::world::{NOTHING, World, tracks, version};

const MINUTE_MS: u64 = 60_000;
const HOUR_MS: u64 = 60 * MINUTE_MS;

fn device(key: &str, is_default: bool) -> OutputDevice {
    OutputDevice {
        key: key.into(),
        name: key.into(),
        kind: OutputKind::Headphones,
        is_default,
        sample_rate_hz: None,
    }
}

fn output(world: &World) -> Option<String> {
    world.now().output.as_ref().map(|output| output.key.clone())
}

#[test]
fn output_lost_pauses() {
    let world = World::new();
    world.audio.set_outputs(vec![device("speakers", true), device("headphones", false)]);
    let device_key = Some("headphones".to_owned());
    world.press(PlaybackIntent::SelectOutput {
        device: device_key.clone(),
    });
    world.play([1, 2]);
    assert_eq!(world.asked(), ["output headphones", "load 1a at 0", "next 2a"]);
    assert_eq!(output(&world), device_key);

    let lost = || AudioEvent::OutputLost {
        device: "headphones".into(),
    };
    world.wait(5_000);
    world.hear(lost());
    world.audio.set_outputs(vec![device("speakers", true)]);
    world.wait(MINUTE_MS);
    assert_eq!(world.asked(), ["pause"], "nothing starts on the speakers");
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 5_000));
    assert_eq!(world.notices(), ["playback.output-lost"]);
    assert_eq!(output(&world).as_deref(), Some("speakers"), "that is where it would play now");

    // Some backends say first that they have paused.
    world.press(PlaybackIntent::Play);
    let token = world.token();
    world.asked();
    world.hear(AudioEvent::Paused { token });
    world.hear(lost());
    assert_eq!(world.stands().0, PlayStatus::Paused);
    assert_eq!(world.notices(), ["playback.output-lost"]);

    world.press(PlaybackIntent::Play);
    world.press(PlaybackIntent::Pause);
    world.hear(lost());
    assert_eq!(world.notices(), NOTHING, "it was silent anyway");

    // Somebody presses play in the same moment, and wants to hear it wherever it comes out.
    world.press(PlaybackIntent::Play);
    world.asked();
    world.audio.emit(lost());
    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["pause", "play"]);
    assert_eq!(world.stands().0, PlayStatus::Playing);
}

#[test]
fn offline_mid_track_pauses_then_recovers() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(60_000);
    world.report();
    world.told();
    world.asked();
    let token = world.token();
    world.servers[0].go_offline(true);
    world.hear(AudioEvent::Waiting { token, on: true });
    assert_eq!(world.stands(), (PlayStatus::Buffering, 1, 60_000));
    world.wait(9_999);
    assert_eq!((world.stands().0, world.notices().len()), (PlayStatus::Buffering, 0));
    world.wait(1);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 60_000));
    assert_eq!(world.notices(), ["playback.cut-off"]);
    assert_eq!(world.asked(), ["pause"]);

    world.wait(MINUTE_MS);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 60_000));
    assert_eq!((world.asked().len(), world.notices().len()), (0, 0), "once is enough");
    world.servers[0].go_offline(false);
    world.wait(5_000);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 60_000));
    assert_eq!(world.asked(), ["next nothing", "stop", "load 1a at 60000", "next 2a"]);
    assert_eq!(world.told(), NOTHING, "it is the same play");
}

#[test]
fn a_dead_stream_waits_for_its_server() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(60_000);
    world.asked();
    world.servers[0].go_offline(true);
    world.fail(world.token(), ErrorCode::Offline);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 60_000), "it has played until now, so nobody skips it");
    assert_eq!(world.notices(), ["playback.cut-off"]);
    world.servers[0].go_offline(false);
    world.wait(5_000);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 60_000));
    assert_eq!(world.asked(), ["next nothing", "stop", "load 1a at 60000", "next 2a"]);

    // The data may also come again by itself.
    let token = world.token();
    world.servers[0].go_offline(true);
    world.hear(AudioEvent::Waiting { token, on: true });
    world.wait(12_000);
    world.hear(AudioEvent::Waiting { token, on: false });
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 60_000));
    assert_eq!(world.asked(), ["pause", "play"]);
}

/// Music that begins by itself in the middle of the night is worse than none.
#[test]
fn nobody_waits_for_a_server_forever() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(60_000);
    let token = world.token();
    world.servers[0].go_offline(true);
    world.hear(AudioEvent::Waiting { token, on: true });
    world.wait(20 * MINUTE_MS);
    world.asked();
    let questions = world.servers[0].calls().len();
    world.servers[0].go_offline(false);
    world.wait(20 * MINUTE_MS);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 60_000));
    assert_eq!(world.asked(), NOTHING);
    assert_eq!(world.servers[0].calls().len(), questions, "nobody asks it any more");
    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["load 1a at 60000", "next 2a"]);
}

#[test]
fn bad_version_falls_back() {
    let world = World::new();
    world.shelf.edit(1, |song| song.versions.push(version(1, 2)));
    world.play([1, 2]);
    assert_eq!(world.asked(), ["load 1a at 0", "next 2a"]);
    world.wait(5_000);
    world.fail(world.token(), ErrorCode::MediaUnplayable);
    assert_eq!(world.asked(), ["next nothing", "stop", "load 1b at 5000", "next 2a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 5_000));
    assert_eq!(world.now().version, Some(version(1, 2).id));

    // Its server may already say so. The next play tries the better one again.
    world.servers[0].fail_next(CoreError::new(ErrorCode::NotFound, "no such file"));
    world.play([1, 2]);
    assert_eq!(world.asked(), ["next nothing", "stop", "load 1b at 0", "next 2a"]);
    assert_eq!(world.notices(), NOTHING);
}

#[test]
fn a_version_that_is_picked_goes_on_at_the_same_place() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(5_000);
    world.told();
    world.asked();
    // Only this one is left, so whatever the policy thinks of wishes, it is the one.
    world.shelf.edit(1, |song| song.versions = vec![version(1, 2)]);
    let pick = |server| PlaybackIntent::SelectVersion {
        track: TrackId(1),
        version: version(1, server).id,
    };
    world.press(pick(2));
    assert_eq!(world.asked(), ["next nothing", "load 1b at 5000", "next 2a"], "the old one plays until then");
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 5_000));
    assert_eq!(world.told(), NOTHING);

    // When it does not work out, the old one simply goes on.
    world.shelf.edit(1, |song| song.versions = vec![version(1, 1)]);
    world.servers[0].remove("1a");
    world.press(pick(1));
    assert_eq!(world.asked(), NOTHING);
    assert_eq!(world.notices(), ["playback.version-unplayable"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 5_000));
}

#[test]
fn three_failures_stop() {
    let world = World::new();
    for file in ["1a", "2a", "3a"] {
        world.servers[0].remove(file);
    }
    world.play(1..=5);
    let read = ["playback.skipped Song 1", "playback.skipped Song 2", "playback.gave-up"];
    assert_eq!(world.notices(), read);
    assert_eq!(world.stands(), (PlayStatus::Failed, 3, 0));
    assert_eq!(world.now().error.as_ref().unwrap().code, ErrorCode::NotFound);
    world.wait(10 * MINUTE_MS);
    assert_eq!(world.asked(), NOTHING);
    assert_eq!(world.told(), NOTHING, "nobody has heard anything");

    world.press(PlaybackIntent::Play);
    assert_eq!(world.notices(), ["playback.skipped Song 3"], "a new try is a new count");
    assert_eq!(world.asked(), ["load 4a at 0", "next 5a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 4, 0));
    assert_eq!(world.now().error, None);
}

#[test]
fn failed_preload_is_replaced_in_time() {
    let world = World::new();
    world.shelf.edit(2, |song| song.versions.push(version(2, 2)));
    world.play([1, 2, 3]);
    assert_eq!(world.asked(), ["load 1a at 0", "next 2a"]);
    world.wait(30_000);
    world.fail(world.next_token(), ErrorCode::MediaUnplayable);
    assert_eq!(world.asked(), ["next nothing", "next 2b"], "another file of the same song");
    world.fail(world.next_token(), ErrorCode::MediaUnplayable);
    assert_eq!(world.asked(), ["next nothing", "next 3a"], "then the song after it");
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 30_000));
    assert_eq!(world.notices(), NOTHING, "nobody misses it yet");
    world.finish();
    assert_eq!(world.notices(), ["playback.skipped Song 2"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 3, 0));

    // Two were left out, and then one fails for real. That is one failure, not three.
    for song in [5, 6] {
        world.shelf.edit(song, |song| song.versions.clear());
    }
    world.play([1, 5, 6, 7, 8]);
    let token = world.next_token();
    world.finish();
    world.asked();
    assert_eq!(world.notices(), ["playback.nobody-has Song 5", "playback.nobody-has Song 6"]);
    world.fail(token, ErrorCode::MediaUnplayable);
    assert_eq!(world.notices(), ["playback.skipped Song 7"]);
    assert_eq!(world.asked(), ["next nothing", "stop", "load 8a at 0"]);
}

/// Nothing can be prepared while the server is away. When it is back in time, nobody has noticed anything.
#[test]
fn a_short_silence_skips_nothing() {
    let world = World::new();
    world.play([1]);
    world.servers[0].go_offline(true);
    world.change(QueueIntent::Append { what: tracks(2..=9) });
    assert_eq!(world.asked(), ["load 1a at 0"]);
    world.servers[0].go_offline(false);
    world.finish();
    assert_eq!(world.asked(), ["load 2a at 0", "next 3a"]);
    assert_eq!(world.notices(), NOTHING);
}

#[test]
fn song_nobody_has_is_skipped() {
    let world = World::new();
    world.shelf.edit(1, |song| song.versions.clear());
    world.play([1, 2, 3]);
    assert_eq!(world.notices(), ["playback.nobody-has Song 1"]);
    assert_eq!(world.asked(), ["load 2a at 0", "next 3a"]);

    world.play([2, 1, 3]);
    assert_eq!(world.asked(), ["next nothing", "stop", "load 2a at 0", "next 3a"]);
    assert_eq!(world.notices(), NOTHING, "it is not its turn yet");
    world.finish();
    assert_eq!(world.notices(), ["playback.nobody-has Song 1"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 3, 0));

    // It is all there is.
    world.play([1]);
    assert_eq!(world.notices(), ["playback.nobody-has Song 1"]);
    assert_eq!(world.stands(), (PlayStatus::Failed, 1, 0));
    assert_eq!(world.now().error.as_ref().unwrap().code, ErrorCode::NotFound);
}

#[test]
fn the_last_song_cannot_be_skipped() {
    let world = World::new();
    world.servers[0].remove("2a");
    world.play([1, 2]);
    world.finish();
    assert_eq!(world.notices(), ["playback.unplayable Song 2"]);
    assert_eq!(world.stands(), (PlayStatus::Failed, 2, 0));

    // This one has left the library while it waited in the queue.
    world.play([1, 3]);
    world.shelf.remove(3);
    world.press(PlaybackIntent::Next);
    assert_eq!(world.stands(), (PlayStatus::Playing, 3, 0), "it was prepared before");
    world.play([4, 5, 6]);
    world.shelf.remove(6);
    world.finish();
    world.finish();
    assert_eq!(world.notices(), ["playback.gone"]);
    assert_eq!(world.stands().0, PlayStatus::Failed);
}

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

#[test]
fn a_missing_device_costs_no_song() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(5_000);
    world.fail(world.token(), ErrorCode::DeviceUnavailable);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 5_000));
    assert_eq!(world.notices(), ["spine.device-unavailable"]);
    world.asked();
    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["load 1a at 5000", "next 2a"]);
}
