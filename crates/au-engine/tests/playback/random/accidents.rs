//! What can happen in one step.

use au_contracts::engine::{
    EngineApi, Intent, PlayTarget, PlaybackIntent, QueueIntent, RepeatMode, ShuffleMode, Start, TrackFilter, TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, TrackId};
use au_contracts::rt::Runtime;
use au_engine::handlers::playback;

use super::{Chaos, SONGS};
use crate::shelf::{tracks, version};

impl Chaos {
    pub fn act(&mut self) {
        match self.rng.u32(0..100) {
            0..30 => self.press_something(),
            30..50 => self.change_the_queue(),
            50..70 => self.disturb_the_backend(),
            70..80 => self.change_something_else(),
            _ => {
                let ms = self.rng.choice([0, 10, 45, 100, 250, 400, 900, 2_500, 12_000]).unwrap();
                self.note(format!("{ms} ms pass"));
                self.pass(ms);
            }
        }
    }

    pub fn dispatch(&mut self, intent: Intent) {
        self.note(format!("{intent:?}"));
        self.world.engine.dispatch(intent);
    }

    fn press_something(&mut self) {
        let play = self.world.now().play;
        let sequence = self.world.engine.next_seek_sequence();
        let rng = &mut self.rng;
        let intent = match rng.u32(0..20) {
            0..3 => PlaybackIntent::Toggle,
            3..6 => PlaybackIntent::Play,
            6..8 => PlaybackIntent::Pause,
            8 => PlaybackIntent::Stop,
            9..13 => PlaybackIntent::Next,
            13..15 => PlaybackIntent::Previous,
            15..17 => PlaybackIntent::SeekTo {
                ms: rng.u32(0..15_000),
                play: play + rng.u64(0..8) / 7, // seldom one that is not there yet
                sequence,
            },
            17 => PlaybackIntent::SeekBy {
                delta_ms: rng.i32(-6_000..6_000),
            },
            18 => PlaybackIntent::SetSpeed {
                value: rng.choice([0.5, 1.0, 1.5, 2.0]).unwrap(),
            },
            _ => {
                let song = rng.i64(1..=SONGS);
                PlaybackIntent::SelectVersion {
                    track: TrackId(song),
                    version: version(song, rng.i64(1..=2)).id,
                }
            }
        };
        if matches!(
            intent,
            PlaybackIntent::Stop
                | PlaybackIntent::Previous
                | PlaybackIntent::SeekTo { .. }
                | PlaybackIntent::SeekBy { .. }
        ) {
            // It may have to wait for songs that the library still looks for.
            self.before.moved_until = self.world.rt.mono_ms() + 1_000;
        }
        self.dispatch(Intent::Playback(intent));
    }

    fn change_the_queue(&mut self) {
        let queue = self.world.queue().active;
        let intent = match self.rng.u32(0..20) {
            0..7 => QueueIntent::Play {
                what: self.some_songs(8),
                start: self.somewhere(),
                shuffle: self.some_order(),
            },
            7..9 => QueueIntent::PlayNext {
                what: self.some_songs(3),
            },
            9..12 => QueueIntent::Append {
                what: self.some_songs(3),
            },
            12..14 => QueueIntent::Remove {
                queue,
                ordinals: (0..self.rng.u32(1..3)).map(|_| self.some_name()).collect(),
            },
            14 => QueueIntent::Move {
                queue,
                ordinal: self.some_name(),
                before: self.rng.bool().then(|| self.some_name()),
            },
            15..17 => QueueIntent::JumpTo {
                queue,
                ordinal: self.some_name(),
            },
            17 => QueueIntent::SetShuffle {
                mode: self.some_order().unwrap_or_default(),
            },
            18 => {
                let modes = [RepeatMode::Off, RepeatMode::All, RepeatMode::One];
                QueueIntent::SetRepeat {
                    mode: self.rng.choice(modes).unwrap(),
                }
            }
            _ => QueueIntent::Clear { queue },
        };
        self.dispatch(Intent::Queue(intent));
    }

    /// Some of them twice. Sometimes there is nothing under this name.
    fn some_songs(&mut self, most: u32) -> PlayTarget {
        match self.rng.u32(0..20) {
            0 => PlayTarget::Liked,
            1 => PlayTarget::Album(AlbumId(1)),
            2 => PlayTarget::List {
                filter: TrackFilter::All,
                sort: TrackSort::default(),
            },
            _ => tracks((0..self.rng.u32(1..=most)).map(|_| self.rng.i64(1..=SONGS))),
        }
    }

    fn somewhere(&mut self) -> Start {
        match self.rng.u32(0..3) {
            0 => Start::First,
            1 => Start::Place {
                index: self.rng.u32(0..9),
            },
            _ => Start::Song {
                id: TrackId(self.rng.i64(1..=SONGS)),
            },
        }
    }

    fn some_order(&mut self) -> Option<ShuffleMode> {
        let orders = [None, None, Some(ShuffleMode::Off), Some(ShuffleMode::Tracks)];
        self.rng.choice(orders).unwrap()
    }

    /// Of an entry that is there, that was there, or that will come.
    fn some_name(&mut self) -> u32 {
        let newest = self.before.names.last_key_value().map_or(0, |(name, _)| *name);
        self.rng.u32(newest.saturating_sub(12)..newest + 3)
    }

    fn disturb_the_backend(&mut self) {
        let codes = [
            ErrorCode::MediaUnplayable,
            ErrorCode::Offline,
            ErrorCode::NotFound,
            ErrorCode::DeviceUnavailable,
        ];
        let code = self.rng.choice(codes).unwrap();
        let radio = self.world.audio.clone();
        match self.rng.u32(0..20) {
            0..3 => {
                self.note("the backend runs dry".into());
                radio.dry(true);
            }
            3..7 => {
                self.note("the backend has data again".into());
                radio.dry(false);
            }
            7..9 => {
                self.note(format!("the backend fails: {code:?}"));
                radio.fail(code);
            }
            9..11 => {
                self.note(format!("the backend cannot play the next song: {code:?}"));
                radio.fail_next(code);
            }
            11..13 => {
                self.note("somebody calls".into());
                radio.turn(false);
            }
            13..15 => {
                self.note("the call is over".into());
                radio.turn(true);
            }
            15 => {
                let says_so = self.rng.bool();
                self.note(format!(
                    "the output is gone, and the backend says that it pauses: {says_so}"
                ));
                radio.lose_output(says_so);
            }
            16..18 => {
                let kind = self.rng.u32(0..6);
                self.note(format!("old news of the kind {kind}"));
                radio.old_news(kind);
            }
            _ => {
                self.note("the song is nearly over".into());
                radio.hurry();
            }
        }
    }

    fn change_something_else(&mut self) {
        let cx = self.world.cx();
        let nth = self.rng.usize(0..2);
        match self.rng.u32(0..12) {
            0..2 => {
                self.note(format!("server {nth} is gone"));
                self.world.servers[nth].go_offline(true);
            }
            2..5 => {
                self.note("all servers are there".into());
                self.world.servers.iter().for_each(|server| server.go_offline(false));
            }
            5 => {
                self.note(format!("server {nth} will be too slow once"));
                let error = CoreError::new(ErrorCode::Timeout, "nobody has answered");
                self.world.servers[nth].fail_next(error);
            }
            6..8 => {
                let song = self.rng.i64(1..=SONGS);
                self.note(format!("somebody likes song {song}, or not any more"));
                self.world.shelf.edit(song, |song| song.state.liked = !song.state.liked);
                cx.slices.library.update(|library| library.revision += 1);
            }
            8 => {
                let ms = self.rng.choice([0, 0, 300]).unwrap();
                self.note(format!("the library needs {ms} ms"));
                self.world.shelf.needs(ms);
            }
            9 => {
                self.note("stop after this song, or not".into());
                let shown = &cx.slices.playback;
                shown.update(|slice| slice.stop_after_current = !slice.stop_after_current);
                playback::look_again(&cx);
            }
            10 => {
                self.note("something else may come next".into());
                playback::look_again(&cx);
            }
            _ => {
                self.note("the user reads the notices".into());
                self.world.notices();
            }
        }
    }
}
