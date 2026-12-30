//! What the user does with the music: play, pause, seek, pick a version.

use au_contracts::engine::{NoticeLevel, PlaybackIntent};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};

use super::Player;
use super::ahead::Next;
use super::line::Step;
use super::stage::{Over, Stage, Wish};
use crate::handlers::playback::find::{Found, Lost, Search};
use crate::handlers::playback::message::{Effect, Question};

impl Player {
    pub(super) fn playback(&mut self, intent: PlaybackIntent) {
        match intent {
            PlaybackIntent::Toggle if self.is_going() => self.pause(),
            PlaybackIntent::Toggle | PlaybackIntent::Play => self.press_play(),
            PlaybackIntent::Pause => self.pause(),
            PlaybackIntent::Stop => self.stop(),
            PlaybackIntent::Next => self.in_turn(Step::Next, None),
            PlaybackIntent::Previous => self.in_turn(Step::Previous, None),
            PlaybackIntent::SeekTo { ms, play, sequence } => {
                // Another song plays by now: the user has not meant this place in that one.
                if self.play.as_ref().is_some_and(|current| current.id == play) {
                    self.seek_sequence = self.seek_sequence.max(sequence);
                    self.seek(ms);
                }
            }
            PlaybackIntent::SeekBy { delta_ms } => {
                let now = self.clock.at(self.around.mono_ms);
                self.seek(now.saturating_add_signed(delta_ms));
            }
            PlaybackIntent::SelectVersion { track, version } => self.select_version(track, version),
            other => self.change_sound(other),
        }
    }

    /// Whether the user takes it for playing, so that "toggle" means "pause".
    pub(super) fn is_going(&self) -> bool {
        let stands_still = matches!(self.stage(), None | Some(Stage::Failed(_) | Stage::CutOff(_)));
        match self.wish_of_line() {
            Some(wish) => wish == Wish::Play,
            None => self.wish == Wish::Play && !stands_still,
        }
    }

    pub(super) fn press_play(&mut self) {
        self.tell_line(Wish::Play);
        self.not_before = 0;
        if self.play.is_none() && self.entries.start_over() {
            self.take_up(0);
        }
        let Some(play) = &mut self.play else {
            if self.line.is_empty() {
                if !self.parking && !matches!(self.ahead.next, Next::Asking { .. }) {
                    self.wish = Wish::Play;
                    self.ask_for_more();
                }
            } else {
                self.wish = Wish::Play; // for the songs that are still on their way
            }
            return;
        };
        play.silent_since = None; // a new try gets all the patience there is
        self.wish = Wish::Play;
        match self.stage() {
            Some(Stage::Failed(_)) => {
                self.failures = 0;
                self.enter(|_| Stage::Resting);
            }
            // The user does not want to wait for the source any longer.
            Some(Stage::CutOff(_)) => self.find(),
            _ => self.wait_anew(),
        }
    }

    pub(super) fn pause(&mut self) {
        self.tell_line(Wish::Pause);
        if self.wish == Wish::Play {
            self.wish = Wish::Pause;
        }
        // Then it does not go on by itself either. Its connection is dead: the next press on play looks for a new one.
        if matches!(self.stage(), Some(Stage::CutOff(_))) {
            self.enter(|_| Stage::Resting);
        }
    }

    fn stop(&mut self) {
        self.tell_line(Wish::Stop);
        self.wish = Wish::Stop;
        self.end_play(Over::Stopped);
        self.enter(|_| Stage::Resting);
        self.clock.set(0, self.around.mono_ms);
    }

    /// The time moves at once. The backend follows when it can.
    pub(super) fn seek(&mut self, ms: u32) {
        if self.play.is_none() {
            return;
        }
        let end_ms = self.clock.end_ms;
        let ms = if end_ms > 0 { ms.min(end_ms) } else { ms };
        if matches!(self.stage(), Some(Stage::RunningOut)) {
            // It is over, but nothing has come after it yet, and the user wants to hear more of it.
            return self.take_up(ms);
        }
        self.clock.set(ms, self.around.mono_ms);
        self.wait_anew();
        if let Some(load) = self.play.as_mut().and_then(|play| play.stage.load_mut()) {
            load.seq += 1;
            let (token, seq) = (load.token, load.seq);
            self.out.push(Effect::Seek { token, ms, seq });
        }
    }

    /// Somebody has just done something. That is no moment to say that the source has been silent for ten seconds.
    pub(super) fn wait_anew(&mut self) {
        let mono_ms = self.around.mono_ms;
        if let Some(load) = self.play.as_mut().and_then(|play| play.stage.load_mut()) {
            load.waiting_since = load.waiting_since.map(|_| mono_ms);
        }
    }

    // ---- another version of the same song

    fn select_version(&mut self, track: TrackId, version: VersionId) {
        self.picked.insert(track, version);
        if matches!(&self.ahead.next, Next::Finding { track: next, .. } if *next == track)
            || matches!(&self.ahead.next, Next::Ready(ready) if ready.found.track.id == track)
        {
            self.drop_ahead();
        }
        let Some(play) = &mut self.play else { return };
        if play.track != track {
            return;
        }
        play.tried.retain(|tried| *tried != version);
        let old = play.switching.take();
        self.out.extend(old.map(Effect::Forget));
        match &play.stage {
            Stage::Loaded(load) if load.found.version.id != version => {}
            Stage::Finding { .. } | Stage::CutOff(_) => return self.find(),
            Stage::Failed(_) => {
                self.failures = 0;
                return self.enter(|_| Stage::Resting);
            }
            // It plays already, or nobody wants to hear it just now.
            Stage::Loaded(_) | Stage::Resting | Stage::RunningOut => return,
        }
        // The old one plays on until the new one is there.
        let search = Search {
            track,
            tried: play.tried.clone(),
            prefer: Some(version),
            allow_saver: false,
            after: None,
        };
        let job = self.ask(Question::Find(search));
        if let Some(play) = &mut self.play {
            play.switching = Some(job);
        }
    }

    /// The picked version is there. It goes on where the old one is.
    pub(super) fn switched(&mut self, found: Result<Box<Found>, Lost>) {
        if let Some(play) = &mut self.play {
            play.switching = None;
        }
        let old = self.load().map(|load| load.found.version.id);
        match found {
            Ok(found) if old != Some(found.version.id) => self.hand_in(found),
            Ok(_) => {} // the policy stays with what plays
            Err(_) => self.say(NoticeLevel::Warning, "playback.version-unplayable"),
        }
    }

    // ---- what this app does not know

    pub(super) fn not_here_yet(&mut self) {
        let error = CoreError::new(ErrorCode::Unsupported, "the player does not know this intent");
        self.out.push(Effect::Report(error));
    }
}
