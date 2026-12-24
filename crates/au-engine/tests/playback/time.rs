//! The time on the screens: it goes on evenly, never jumps back, and is at once where the user wants it.

use au_contracts::audio::AudioEvent;
use au_contracts::engine::{EngineApi, Intent, PlayStatus, PlaybackIntent};
use au_contracts::rt::Runtime;

use crate::radio::Radio;
use crate::world::{NOTHING, World};

#[test]
fn old_positions_after_a_seek_are_ignored() {
    let world = World::new();
    world.play([1]);
    world.wait(10_000);
    let token = world.token();
    for nth in 1..=10 {
        let target = 10_000 + nth * 15_000;
        world.seek(target);
        assert_eq!(world.position(), target);
        // The backend had said this before it heard of the seek.
        for ms in [target - 15_000, target + 9_000] {
            world.hear(AudioEvent::Position {
                token,
                seq: nth - 1,
                ms,
                at_mono_ms: world.rt.mono_ms(),
                heard_ms: 10_000,
            });
            assert_eq!(world.position(), target, "seek {nth}, and then {ms}");
        }
        world.wait(400);
        assert_eq!(world.position(), target + 400);
    }
}

/// This backend says nothing before it is asked to.
#[test]
fn a_seek_shows_before_the_backend_knows_of_it() {
    let world = World::with(3, [0, 0], Radio::new);
    world.play([1, 2]);
    while world.audio.tell(1) {
        world.rest();
    }
    world.wait(5_000);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 5_000));
    for target in [90_000, 30_000, 60_000] {
        world.seek(target);
        assert_eq!(world.stands(), (PlayStatus::Playing, 1, target));
    }
    while world.audio.tell(1) {
        world.rest();
        assert_eq!(world.position(), 60_000, "what it says about the first two is old");
    }
}

/// The backend has begun the next song, and the player does not know it yet.
#[test]
fn a_seek_at_the_change_of_songs_stays_in_its_song() {
    let world = World::with(3, [0, 0], Radio::new);
    world.play([1, 2]);
    while world.audio.tell(1) {
        world.rest();
    }
    world.audio.hurry();
    world.wait(3_000);
    world.audio.tick();
    world.seek(90_000);
    while world.audio.tell(1) {
        world.rest();
    }
    world.audio.tick();
    while world.audio.tell(1) {
        world.rest();
    }
    let (status, song, ms) = world.stands();
    assert_eq!((status, song), (PlayStatus::Playing, 2));
    assert!(ms < 5_000, "the second song is at {ms} ms");
}

#[test]
fn seek_is_acknowledged() {
    let world = World::new();
    world.play([1, 2]);
    world.asked();
    let play = world.now().play;
    let seek = |ms, sequence| PlaybackIntent::SeekTo { ms, play, sequence };
    // The last one comes from a media key: nobody waits for it, but somebody still waits for the second.
    for intent in [seek(10_000, 1), seek(20_000, 2), seek(30_000, 0)] {
        world.engine.dispatch(Intent::Playback(intent));
    }
    world.rest();
    let now = world.now();
    assert_eq!((now.seek_sequence, now.position_ms), (2, 30_000));
    assert_eq!(world.asked(), ["seek 30000"]);

    let of_another_song = PlaybackIntent::SeekTo {
        ms: 5_000,
        play: play + 1,
        sequence: 3,
    };
    world.press(of_another_song);
    assert_eq!((world.now().seek_sequence, world.position()), (2, 30_000));
    assert_eq!(world.asked(), NOTHING);

    // Also when nothing is loaded. It begins there as soon as somebody wants to hear it.
    world.press(PlaybackIntent::Stop);
    world.press(seek(40_000, 4));
    assert_eq!(world.now().seek_sequence, 4);
    assert_eq!(world.stands(), (PlayStatus::Idle, 1, 40_000));
    world.asked();
    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["load 1a at 40000", "next 2a"]);
}

#[test]
fn seeking_by_a_step_stays_in_the_song() {
    let world = World::new();
    world.play([1]);
    world.wait(7_000);
    for (delta_ms, position) in [(-5_000, 2_000), (-5_000, 0), (15_000, 15_000), (900_000, 200_000)] {
        world.press(PlaybackIntent::SeekBy { delta_ms });
        assert_eq!(world.position(), position);
    }
}

#[test]
fn speed_change_keeps_the_time() {
    let world = World::new();
    world.play([1]);
    world.wait(10_123);
    world.press(PlaybackIntent::SetSpeed { value: 1.5 });
    let now = world.now();
    assert_eq!((now.position_ms, now.at_mono_ms, now.dsp.speed), (10_123, 10_123, 1.5));
    world.wait(2_000);
    assert_eq!(world.position(), 13_123);
    world.press(PlaybackIntent::SetSpeed { value: 0.5 });
    assert_eq!(world.position(), 13_123);
    world.wait(1_000);
    assert_eq!(world.position(), 13_623);

    // While it stands still, there is nothing to count.
    world.press(PlaybackIntent::Pause);
    world.wait(9_000);
    world.press(PlaybackIntent::SetSpeed { value: 1.0 });
    assert_eq!(world.position(), 13_623);
}

#[test]
fn the_slice_changes_four_times_a_second() {
    let world = World::new();
    world.play([1]);
    let mut slice = world.engine.slices().playback.clone();
    slice.mark_unchanged();
    let mut changes = 0;
    for _ in 0..100 {
        world.wait(20);
        world.report();
        changes += i32::from(slice.has_changed().unwrap());
        slice.mark_unchanged();
    }
    assert!((1..=8).contains(&changes), "{changes} in two seconds");
}
