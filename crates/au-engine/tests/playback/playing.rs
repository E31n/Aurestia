//! From song to song.

use au_contracts::audio::AudioEvent;
use au_contracts::engine::{EngineApi, Intent, PlayStatus, PlaybackIntent, QueueIntent, RepeatMode};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{TrackId, VersionId};
use au_engine::spine::Event;
use au_testkit::START;

use crate::shelf::{LENGTH_MS, tracks, version};
use crate::world::{NOTHING, World};

#[test]
fn plays_and_preloads() {
    let world = World::new();
    world.play([1, 2, 3]);
    assert_eq!(world.asked(), ["load 1a at 0", "next 2a"]);
    assert_eq!(world.told(), ["1 begins with 1a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0));
    assert_eq!((world.queue().place, world.next()), (Some(0), vec![2, 3]));
    let now = world.now();
    let song = now.track.as_ref().unwrap();
    assert_eq!(
        (now.play, now.duration_ms, song.title.as_str()),
        (1, LENGTH_MS, "Song 1")
    );
    let file = &song.versions[0];
    assert_eq!((now.version, now.format), (Some(file.id), Some(file.format)));

    world.wait(20_000);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 20_000));
    world.finish();
    assert_eq!(
        world.asked(),
        ["next 3a"],
        "it goes on by itself, and is ready for the one after"
    );
    assert_eq!(world.told(), ["1 finishes 1a, heard 200000", "2 begins with 2a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));
    assert_eq!((world.queue().place, world.next()), (Some(1), vec![3]));

    world.finish();
    world.finish();
    assert_eq!(world.asked(), NOTHING);
    let end = [
        "2 finishes 2a, heard 200000",
        "3 begins with 3a",
        "3 finishes 3a, heard 200000",
        "queue ends",
    ];
    assert_eq!(world.told(), end);
    assert_eq!(world.stands(), (PlayStatus::Idle, 3, 0));
    assert_eq!(world.notices(), NOTHING);
}

#[test]
fn the_end_of_the_queue_is_no_dead_end() {
    let world = World::new();
    world.play([1]);
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Idle, 1, 0));
    world.press(PlaybackIntent::Play);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0), "the same once more");

    world.finish();
    world.change(QueueIntent::Append { what: tracks([2]) });
    assert_eq!(world.stands(), (PlayStatus::Idle, 1, 0), "nobody has pressed play");
    world.press(PlaybackIntent::Toggle);
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));

    let queue = world.queue().active;
    world.change(QueueIntent::Clear { queue });
    assert_eq!(world.stands(), (PlayStatus::Idle, 0, 0));
    world.press(PlaybackIntent::Play);
    assert_eq!(world.notices(), ["queue.empty"]);
}

#[test]
fn previous_rule() {
    let world = World::new();
    world.play([1, 2, 3]);
    world.press(PlaybackIntent::Next);
    world.wait(2_999);
    world.press(PlaybackIntent::Previous);
    assert_eq!(
        world.stands(),
        (PlayStatus::Playing, 1, 0),
        "under three seconds: the one before"
    );

    world.wait(3_000);
    let play = world.now().play;
    world.press(PlaybackIntent::Previous);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0));
    world.wait(1_000);
    world.press(PlaybackIntent::Previous);
    assert_eq!(
        world.stands(),
        (PlayStatus::Playing, 1, 0),
        "nothing is before the first one"
    );
    assert_eq!(world.now().play, play, "going back to the beginning is no new play");
}

#[test]
fn rapid_next_only_loads_last() {
    let world = World::new();
    world.play(1..=30);
    world.asked();
    let resolved = world.servers[0].calls().len();
    for _ in 0..20 {
        world.engine.dispatch(Intent::Playback(PlaybackIntent::Next));
    }
    world.rest();
    assert_eq!(
        world.stands(),
        (PlayStatus::Loading, 21, 0),
        "the screen shows it at once"
    );
    world.wait(250);
    assert_eq!(world.asked(), ["next nothing", "stop", "load 21a at 0", "next 22a"]);
    assert_eq!(world.servers[0].calls()[resolved..], ["resolve 21a", "resolve 22a"]);
    let told = ["1 begins with 1a", "1 leaves 1a, heard 0", "21 begins with 21a"];
    assert_eq!(world.told(), told);

    // One press after the other. The first one does not have to wait.
    world.wait(10_000);
    for _ in 0..5 {
        world.press(PlaybackIntent::Next);
        world.wait(100);
    }
    let asked = ["next nothing", "load 22a at 0", "next 23a", "next nothing", "stop"];
    assert_eq!(world.asked(), asked);
    world.wait(150);
    assert_eq!(world.asked(), ["load 26a at 0", "next 27a"]);
}

#[test]
fn heard_time_comes_from_the_player() {
    let world = World::new();
    world.shelf.edit(1, |song| song.versions.push(version(1, 2)));
    world.play([1, 2, 3]);
    world.wait(10_000);
    world.seek(150_000);
    world.finish();
    let told = ["1 begins with 1a", "1 finishes 1a, heard 60000", "2 begins with 2a"];
    assert_eq!(world.told(), told, "nobody has heard what was skipped");

    world.wait(4_000);
    world.report();
    world.wait(200);
    world.press(PlaybackIntent::Next);
    assert_eq!(world.told(), ["2 leaves 2a, heard 4000", "3 begins with 3a"]);

    // This one needs two loads.
    world.play([1, 2]);
    world.told();
    world.wait(5_000);
    world.report();
    world.fail(world.token(), ErrorCode::MediaUnplayable);
    world.wait(3_000);
    world.report();
    world.press(PlaybackIntent::Next);
    assert_eq!(world.told(), ["4 leaves 1b, heard 8000", "5 begins with 2a"]);
}

#[test]
fn every_play_ends_once() {
    let world = World::new();
    world.play([1, 2]);
    world.change(QueueIntent::SetRepeat { mode: RepeatMode::One });
    world.finish();
    world.finish();
    world.wait(10_000);
    world.seek(0);
    world.seek(5_000);
    world.press(PlaybackIntent::Stop);
    world.press(PlaybackIntent::Stop);
    world.press(PlaybackIntent::Play);
    world.close();
    let told = [
        "1 begins with 1a",
        "1 finishes 1a, heard 200000",
        "2 begins with 1a", // the same song again is a new play
        "2 finishes 1a, heard 200000",
        "3 begins with 1a",
        "3 leaves 1a, heard 10000", // going back in it is not
        "4 begins with 1a",
        "4 leaves 1a, heard 0",
    ];
    assert_eq!(world.told(), told);
}

#[test]
fn an_end_knows_its_beginning() {
    let world = World::new();
    world.wait(1_000);
    world.play([1]);
    world.wait(3_000);
    world.report();
    world.wait(100);
    world.press(PlaybackIntent::Stop);
    let begins = Event::PlayStarted {
        play: 1,
        track: TrackId(1),
        version: VersionId(11),
        at: START + 1_000,
    };
    let ends = Event::PlayEnded {
        play: 1,
        track: TrackId(1),
        version: VersionId(11),
        started_at: START + 1_000,
        heard_ms: 3_000,
        completed: false,
    };
    assert_eq!(world.events(), [begins, ends]);
}

#[test]
fn stopped_song_begins_again() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(5_000);
    world.asked();
    world.press(PlaybackIntent::Stop);
    assert_eq!(world.asked(), ["next nothing", "stop"]);
    assert_eq!(world.stands(), (PlayStatus::Idle, 1, 0));
    world.press(PlaybackIntent::Toggle);
    assert_eq!(world.asked(), ["load 1a at 0", "next 2a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0));
}

#[test]
fn who_pauses_while_it_loads_hears_nothing() {
    let world = World::slow(10, 500);
    world.play([1, 2]);
    assert_eq!(
        world.stands(),
        (PlayStatus::Loading, 1, 0),
        "the title does not wait for the server"
    );
    world.press(PlaybackIntent::Pause);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 0));
    world.wait(1_000);
    assert_eq!(world.asked(), ["load 1a at 0, paused", "next 2a"]);
    assert_eq!(world.told(), NOTHING);
    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["play"]);
    assert_eq!(world.told(), ["1 begins with 1a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0));
}

/// A phone call, or the buttons of the backend itself.
#[test]
fn who_pauses_it_elsewhere_can_go_on_there() {
    let world = World::new();
    world.play([1, 2]);
    world.wait(8_000);
    world.asked();
    world.told();
    let token = world.token();
    world.hear(AudioEvent::Paused { token });
    world.wait(60_000);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 8_000));
    world.hear(AudioEvent::Started { token });
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 8_000));
    assert_eq!(world.asked(), NOTHING, "nobody gets in its way");
    assert_eq!(world.told(), NOTHING);
}

#[test]
fn a_song_that_goes_makes_room_for_the_next() {
    let world = World::new();
    world.play([1, 2, 3]);
    world.wait(5_000);
    let queue = world.queue().active;
    world.change(QueueIntent::Remove {
        queue,
        ordinals: vec![0, 1],
    });
    assert_eq!(world.stands(), (PlayStatus::Playing, 3, 0));
    world.press(PlaybackIntent::Pause);
    world.change(QueueIntent::Remove {
        queue,
        ordinals: vec![2],
    });
    assert_eq!(world.stands(), (PlayStatus::Idle, 0, 0));
    assert_eq!(world.queue().count, 0);
}
