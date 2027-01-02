//! What other modules have to do with the player: they save it, tell it when to end, and change what it shows.

use au_contracts::audio::{AudioEvent, EqCurve, PlayToken};
use au_contracts::engine::{
    ItemOrigin, PlayStatus, PlaybackIntent, QueueIntent, RepeatMode, ShuffleMode, SleepMode, SleepState, Start,
};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{QueueId, TrackId};
use au_engine::handlers::playback;
use au_engine::spine::Event;
use au_testkit::AudioCall;

use crate::shelf::{song, tracks};
use crate::world::{NOTHING, World};

#[test]
fn comes_back_as_it_was() {
    let world = World::new();
    world.press(PlaybackIntent::SetSpeed { value: 1.25 });
    world.press(PlaybackIntent::SetVolume { value: 0.3 });
    world.change(QueueIntent::SetRepeat { mode: RepeatMode::All });
    world.change(QueueIntent::Play {
        what: tracks(1..=20),
        start: Start::Place { index: 4 },
        shuffle: Some(ShuffleMode::Tracks),
    });
    world.change(QueueIntent::Remove {
        queue: QueueId(1),
        ordinals: vec![0, 19],
    });
    world.press(PlaybackIntent::Next);
    world.wait(42_000);
    let song = world.stands().1;
    let saved = playback::saved(&world.cx());
    assert_eq!((saved.position_ms, saved.entries.len()), (52_500, 18));

    // The app starts again.
    let again = World::new();
    let cx = again.cx();
    let back = playback::bring_back(&cx, saved.clone(), false);
    assert_eq!(again.rt.block_on(back), Ok(()));
    assert_eq!(again.stands(), (PlayStatus::Paused, song, 52_500));
    assert_eq!(
        again.asked(),
        ["dsp"],
        "nothing is loaded before somebody wants to hear it"
    );
    let (old, new) = (world.queue(), again.queue());
    assert_eq!(
        (&new.current, &new.next, new.place),
        (&old.current, &old.next, old.place)
    );
    assert_eq!((new.active, new.count), (old.active, old.count));
    assert_eq!((new.shuffle, new.repeat), (old.shuffle, old.repeat));
    assert_eq!(again.now().dsp, world.now().dsp);
    assert_eq!(playback::saved(&cx), saved);
    again.press(PlaybackIntent::Play);
    assert_eq!(again.asked()[0], format!("load {song}a at 52500"));

    // Whoever comes back too late must not take the music away that the user has begun meanwhile.
    again.play([30]);
    let late = playback::bring_back(&cx, saved.clone(), false);
    assert_eq!(again.rt.block_on(late).unwrap_err().code, ErrorCode::Conflict);
    assert_eq!(again.stands(), (PlayStatus::Playing, 30, 0));
    // Another queue is another matter: the user wants it now.
    let switched = playback::bring_back(&cx, saved, true);
    assert_eq!(again.rt.block_on(switched), Ok(()));
    again.rest();
    assert_eq!(again.stands(), (PlayStatus::Playing, song, 52_500));
}

#[test]
fn the_song_from_last_time_loads_before_anybody_presses_play() {
    let world = World::new();
    world.play([1, 2, 3]);
    world.wait(42_000);
    let saved = world.close();
    let restart = || {
        let again = World::new();
        let cx = again.cx();
        let back = playback::bring_back(&cx, saved.clone(), false);
        assert_eq!(again.rt.block_on(back), Ok(()));
        again.asked();
        again
    };

    let again = restart();
    let play = again.now().play;
    playback::restored(&again.cx(), play, 42_000, false);
    again.rest();
    assert_eq!(again.asked(), ["load 1a at 42000, paused", "next 2a"]);
    again.wait(5 * 60_000);
    assert_eq!(again.stands(), (PlayStatus::Paused, 1, 42_000), "it stays silent");
    assert_eq!(again.told(), NOTHING);
    again.press(PlaybackIntent::Play);
    assert_eq!(again.asked(), ["play"], "it is there already");
    assert_eq!(again.stands(), (PlayStatus::Playing, 1, 42_000));

    // Without its source the song waits as before, and the user reads nothing about it.
    let again = restart();
    for server in &again.servers {
        server.go_offline(true);
    }
    playback::restored(&again.cx(), again.now().play, 42_000, false);
    again.rest();
    assert_eq!(again.stands(), (PlayStatus::Paused, 1, 42_000));
    assert_eq!(again.notices(), NOTHING);

    // The user was faster.
    let again = restart();
    let play = again.now().play;
    again.play([5]);
    again.asked();
    playback::restored(&again.cx(), play, 42_000, false);
    again.rest();
    assert_eq!(again.asked(), NOTHING);
}

#[test]
fn the_end_can_be_saved() {
    let world = World::new();
    world.play([1, 2, 3]);
    world.press(PlaybackIntent::Next);
    world.wait(8_000);
    world.asked();
    let saved = world.close();
    assert_eq!((saved.current, saved.position_ms), (Some(1), 8_000));
    assert_eq!(world.asked(), ["stop"]);
    let told = [
        "1 begins with 1a",
        "1 leaves 1a, heard 0",
        "2 begins with 2a",
        "2 leaves 2a, heard 0",
    ];
    assert_eq!(world.told(), told);
}

#[test]
fn the_music_ends_where_it_shall() {
    let world = World::new();
    let cx = world.cx();
    world.shelf.goes_on_with([7]);
    world.play([1, 2]);
    cx.slices.playback.update(|slice| slice.stop_after_current = true);
    playback::look_again(&cx);
    world.rest();
    assert_eq!(world.asked(), ["load 1a at 0", "next 2a", "next nothing"]);
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Idle, 1, 0));
    assert_eq!(world.told(), ["1 begins with 1a", "1 finishes 1a, heard 200000"]);

    // The next press on play goes on with the next song. That is the last one, although others would follow.
    cx.slices.playback.update(|slice| {
        slice.stop_after_current = false;
        slice.sleep = Some(SleepState {
            mode: SleepMode::EndOfQueue,
            ends_at_mono_ms: None,
        });
    });
    playback::look_again(&cx);
    world.press(PlaybackIntent::Play);
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Idle, 2, 0));
    let told = ["2 begins with 2a", "2 finishes 2a, heard 200000", "queue ends"];
    assert_eq!(world.told(), told);
    assert_eq!(world.queue().count, 2);
}

#[test]
fn a_failed_last_song_cannot_restart_a_sleeping_queue() {
    let world = World::new();
    world.change(QueueIntent::SetRepeat { mode: RepeatMode::All });
    world.play([1, 2]);
    world.press(PlaybackIntent::Sleep {
        mode: SleepMode::EndOfQueue,
    });
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));
    world.fail(world.next_token(), ErrorCode::MediaUnplayable);
    assert_eq!(world.stands(), (PlayStatus::Failed, 2, 0));
    assert_eq!(world.queue().repeat, RepeatMode::All);
    assert_eq!(world.now().sleep, None);
    assert_eq!(world.told().last().unwrap(), "queue ends");
}

#[test]
fn it_goes_on_by_itself() {
    let world = World::new();
    world.shelf.goes_on_with([7, 8]);
    world.play([1]);
    assert_eq!(world.asked(), ["load 1a at 0", "next 7a"], "without a gap");
    let origins: Vec<ItemOrigin> = world.queue().next.iter().map(|item| item.origin).collect();
    assert_eq!(origins, [ItemOrigin::Autoplay; 2]);
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Playing, 7, 0));

    world.shelf.goes_on_with([]);
    world.finish();
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Idle, 8, 0));
    assert_eq!(world.told().last().unwrap(), "queue ends");
}

#[test]
fn a_change_in_the_library_shows() {
    let world = World::new();
    world.play([1, 2]);
    world.shelf.edit(1, |song| song.state.liked = true);
    world.shelf.edit(2, |song| song.title = "Another name".into());
    world.cx().slices.library.update(|library| library.revision += 1);
    world.rest();
    assert!(world.now().track.as_ref().unwrap().state.liked);
    assert_eq!(world.queue().next[0].title, "Another name");
    assert_eq!(world.told(), ["1 begins with 1a"]);
}

#[test]
fn sound_settings_reach_the_backend_and_the_screens() {
    let world = World::new();
    for intent in [
        PlaybackIntent::SetVolume { value: 7.0 },
        PlaybackIntent::SetCrossfade { ms: 4_000 },
        PlaybackIntent::SetMono { on: true },
        PlaybackIntent::SetEq {
            curve: Some(EqCurve::flat()),
        },
    ] {
        world.press(intent);
    }
    let shown = world.now().dsp.clone();
    assert_eq!((shown.volume, shown.crossfade_ms, shown.mono), (1.0, 4_000, true));
    assert_eq!(world.audio.calls().last(), Some(&AudioCall::Dsp(shown.clone())));
    world.asked();

    let mut nine_bands = EqCurve::flat();
    nine_bands.bands.pop();
    for intent in [
        PlaybackIntent::SetBalance { value: f32::NAN },
        PlaybackIntent::SetEq {
            curve: Some(nine_bands),
        },
    ] {
        world.press(intent);
        assert_eq!(world.notices(), ["spine.invalid-input"]);
    }
    world.press(PlaybackIntent::SetMono { on: true });
    assert_eq!(world.now().dsp, shown);
    assert_eq!(world.asked(), NOTHING);
}

/// The waveform also comes from a smaller copy, which nobody may keep for the original.
#[test]
fn every_stream_that_arrived_is_told() {
    let world = World::new();
    world.play([1]);
    world.events();
    let path = "/cache/1".to_owned();
    world.hear(AudioEvent::Stored {
        token: world.token(),
        path: path.clone(),
    });
    let events = world.events();
    assert!(
        matches!(&events[0], Event::StreamArrived { track: TrackId(1), path: at, .. } if *at == path),
        "{events:?}"
    );
}

#[test]
fn a_manual_skip_keeps_the_preloaded_duration_on_the_new_audio_token() {
    let world = World::new();
    world.shelf.edit(2, |track| track.duration_ms = 0);
    world.play([1, 2]);
    let preload = world.next_token();
    world.hear(AudioEvent::Loaded {
        token: preload,
        format: song(2).versions[0].format,
        duration_ms: 182_250,
    });
    world.press(PlaybackIntent::Next);
    assert_ne!(world.token(), preload);
    assert!(world.audio.calls().iter().any(|call| matches!(call,
        AudioCall::Load { item, .. } if item.track == TrackId(2) && item.duration_ms == 182_250
    )));
    assert_eq!(world.now().duration_ms, 182_250);
    assert_eq!(world.now().track.as_ref().unwrap().duration_ms, 182_250);
}

#[test]
fn a_late_open_cannot_supply_the_length_of_a_replacement_play() {
    let world = World::new();
    world.shelf.edit(1, |track| track.duration_ms = 0);
    world.play([1]);
    let token = world.token();
    world.play([1]);
    assert_ne!(world.token(), token);
    world.hear(AudioEvent::Loaded {
        token,
        format: song(1).versions[0].format,
        duration_ms: 215_000,
    });
    assert_eq!(world.now().duration_ms, 0);
    assert_eq!(world.queue().current.as_ref().unwrap().duration_ms, 0);
}

#[test]
fn a_server_hint_can_be_replaced_but_never_persisted_as_an_exact_length() {
    let world = World::new();
    world.shelf.edit(1, |track| track.duration_ms = 0);
    world.play([1]);
    let token = world.token();
    world.events();
    world.hear(AudioEvent::DurationHint {
        token,
        duration_ms: 120_000,
    });
    assert_eq!(world.now().duration_ms, 120_000);
    assert_eq!(world.queue().current.as_ref().unwrap().duration_ms, 0);
    assert!(!world.events().iter().any(|e| matches!(e, Event::LengthLearned { .. })));
    world.hear(AudioEvent::Loaded {
        token,
        format: song(1).versions[0].format,
        duration_ms: 121_003,
    });
    world.hear(AudioEvent::DurationHint {
        token,
        duration_ms: 119_000,
    });
    assert_eq!(world.now().duration_ms, 121_003);
    assert!(world.events().iter().any(|e| matches!(
        e,
        Event::LengthLearned {
            duration_ms: 121_003,
            ..
        }
    )));
}

/// The library keeps it, so that the lists and the lyrics know it from now on.
#[test]
fn a_length_nobody_knew_is_told_once() {
    let world = World::new();
    world.shelf.edit(1, |song| song.duration_ms = 0);
    world.play([1, 2]);
    world.events();
    let opened = |token| AudioEvent::Loaded {
        token,
        format: song(1).versions[0].format,
        duration_ms: 215_000,
    };
    world.hear(opened(world.token()));
    world.hear(opened(world.token()));
    let learned: Vec<_> = world
        .events()
        .into_iter()
        .filter(|event| matches!(event, Event::LengthLearned { .. }))
        .collect();
    assert_eq!(learned.len(), 1, "{learned:?}");
    assert!(matches!(
        learned[0],
        Event::LengthLearned {
            duration_ms: 215_000,
            ..
        }
    ));
}

/// A stream may only be complete when the next song plays already.
#[test]
fn a_stored_stream_names_its_version() {
    let world = World::new();
    world.play([1, 2, 3]);
    let token = world.token();
    world.press(PlaybackIntent::Next);
    world.told();
    let path = "/cache/1".to_owned();
    world.hear(AudioEvent::Stored { token, path });
    assert_eq!(world.told(), ["1a is at /cache/1"]);
    let token = PlayToken(token.0 + 1_000);
    let path = "/cache/2".to_owned();
    world.hear(AudioEvent::Stored { token, path });
    assert_eq!(world.told(), NOTHING);
}
