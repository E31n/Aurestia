//! Bursts of input and interruptions, all on the fake clock.

use au_contracts::audio::{AudioBackend, AudioEvent, OutputDevice, OutputKind};
use au_contracts::engine::{EngineApi, Intent, PlayStatus, PlaybackIntent};

use crate::shelf::LENGTH_MS;
use crate::world::{NOTHING, World};

/// Queue a whole drag without allowing the engine to process any of it yet.
fn scrub(world: &World) -> (u32, u64) {
    let play = world.now().play;
    let mut ms = world.position();
    let mut sequence = 0;
    for _ in 0..256 {
        sequence = world.engine.next_seek_sequence();
        ms = (ms + 79_019) % LENGTH_MS;
        world
            .engine
            .dispatch(Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence }));
    }
    (ms, sequence)
}

#[test]
fn rapid_seeks_and_skips_only_load_the_last_selection() {
    let world = World::of(130);
    world.play(1..=130);
    world.asked();
    for song in (17..=129).step_by(16) {
        let (ms, sequence) = scrub(&world);
        world.rest();
        assert_eq!(world.asked(), [format!("seek {ms}")]);
        assert_eq!((world.position(), world.now().seek_sequence), (ms, sequence));

        let old_play = world.now().play;
        let old_token = world.token();
        for _ in 0..16 {
            world.engine.dispatch(Intent::Playback(PlaybackIntent::Next));
        }
        world.rest();
        assert_eq!(world.stands(), (PlayStatus::Loading, song, 0));
        assert_eq!(world.asked(), ["next nothing", "stop"]);

        // Scrub back and forth while the skip delay is still running. The old
        // window releases its slider last, after the current one.
        let (target, sequence) = scrub(&world);
        world.press(PlaybackIntent::SeekTo {
            ms: 1,
            play: old_play,
            sequence: world.engine.next_seek_sequence(),
        });
        assert_eq!(world.now().seek_sequence, sequence);
        world.wait(249);
        assert_eq!(world.stands(), (PlayStatus::Loading, song, target));
        assert_eq!(world.asked(), NOTHING);
        world.wait(1);
        assert_eq!(
            world.asked(),
            [format!("load {song}a at {target}"), format!("next {}a", song + 1)]
        );
        world.hear(AudioEvent::Paused { token: old_token });
        world.wait(500);
        world.report();
        assert_eq!(world.stands(), (PlayStatus::Playing, song, target + 500));
    }
    assert_eq!(world.next(), [130]);
    assert_eq!(world.notices(), NOTHING);
}

#[test]
fn bluetooth_loss_cancels_network_resume_until_play() {
    let world = World::new();
    let device = |key: &str, kind, is_default| OutputDevice {
        key: key.into(),
        name: key.into(),
        kind,
        is_default,
        sample_rate_hz: None,
    };
    let speakers = device("speakers", OutputKind::Speakers, true);
    let headset = device("headset", OutputKind::Bluetooth, false);
    world.audio.set_outputs(vec![speakers.clone(), headset.clone()]);
    world.press(PlaybackIntent::SelectOutput {
        device: Some(headset.key.clone()),
    });
    world.play([1, 2]);
    world.wait(12_000);
    world.report();
    let token = world.token();
    world.told();
    world.asked();
    world.servers[0].go_offline(true);
    world.hear(AudioEvent::Waiting { token, on: true });
    world.wait(10_000);
    assert_eq!(world.asked(), ["pause"]);
    assert_eq!(world.notices(), ["playback.cut-off"]);

    world.hear(AudioEvent::OutputLost {
        device: headset.key.clone(),
    });
    world.audio.set_outputs(vec![speakers.clone()]);
    world.rest();
    assert_eq!(world.now().output.as_ref(), Some(&speakers));
    assert_eq!(world.asked(), ["next nothing", "stop"]);
    assert_eq!(world.notices(), ["playback.output-lost"]);
    world.servers[0].go_offline(false);
    world.hear(AudioEvent::Waiting { token, on: false });
    world.wait(10_000);
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 12_000));
    world.audio.set_outputs(vec![speakers, headset.clone()]);
    world.wait(10_000);
    assert_eq!(world.now().output.as_ref(), Some(&headset));
    assert_eq!(world.stands(), (PlayStatus::Paused, 1, 12_000));
    assert_eq!(world.asked(), NOTHING);

    world.press(PlaybackIntent::Play);
    assert_eq!(world.asked(), ["load 1a at 12000", "next 2a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 12_000));
    assert_eq!(world.told(), NOTHING);
}

#[test]
fn backend_suspend_and_resume_exclude_sleep_from_listening_time() {
    let world = World::new();
    world.play([1, 2]);
    world.seek(90_000);
    world.asked();
    for elapsed in [1_000, 2_000, 3_000] {
        world.wait(1_000);
        // Suspend at the backend so its own position and heard time freeze too.
        world.audio.pause();
        world.wait(3_600_000);
        assert_eq!(world.stands(), (PlayStatus::Paused, 1, 90_000 + elapsed));
        world.audio.play();
        world.rest();
        world.report();
        assert_eq!(world.stands(), (PlayStatus::Playing, 1, 90_000 + elapsed));
        assert_eq!(world.asked(), ["pause", "play"]);
    }
    world.press(PlaybackIntent::Next);
    assert_eq!(
        world.told(),
        ["1 begins with 1a", "1 leaves 1a, heard 3000", "2 begins with 2a"]
    );
}
