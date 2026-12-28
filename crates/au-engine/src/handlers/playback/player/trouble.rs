//! When something does not play: another version, the next song, or waiting until the source is back.

use au_contracts::engine::{Notice, NoticeLevel};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;

use super::Player;
use super::stage::{CutOff, Over, Stage, Wish};
use crate::handlers::playback::find::Lost;
use crate::handlers::playback::message::{Effect, Question};
use crate::spine::notice;

/// So many songs in a row, and the music stops. Else an empty connection would run through the whole queue.
const MOST_FAILURES: u32 = 3;
/// When nothing comes for so long, the song pauses.
const TOO_LONG_MS: u64 = 10_000;
/// How often a silent source is asked whether it is back.
const CHECK_MS: u64 = 5_000;
/// After that nobody waits for it any more. Music that begins by itself in the middle of the night is worse than none.
const PATIENCE_MS: u64 = 15 * 60_000;

use super::super::find::{preferred_error, source_failure};

impl Player {
    /// The backend cannot go on with what it plays.
    pub(super) fn load_failed(&mut self, error: CoreError) {
        let Some(play) = &mut self.play else { return };
        let Some(load) = play.stage.load() else { return };
        let version = load.found.version.id;
        let expired = load.found.has_expired(self.around.unix_ms);
        tracing::debug!(play = play.id, version = version.0, expired, code = ?error.code, "failed: {}", error.message);
        if matches!(play.stage, Stage::CutOff(_)) {
            return self.keep_waiting();
        }
        if self.wish != Wish::Play {
            // Nobody listens. When somebody does, it is early enough to look again.
            return self.enter(|_| Stage::Resting);
        }
        if error.code == ErrorCode::DeviceUnavailable {
            // With the song everything is all right.
            self.wish = Wish::Pause;
            self.out.push(Effect::Report(error));
            return self.enter(|_| Stage::Resting);
        }
        // An address that has grown old is no failure. The version is as good as before.
        if !expired && !load.found.substitute {
            play.tried.push(version);
            play.error = preferred_error(play.error.take(), Some(error), cfg!(target_os = "android"));
        }
        self.find();
    }

    /// Nobody has found anything for the current song.
    pub(super) fn lost(&mut self, lost: Lost) {
        if self.wish != Wish::Play {
            return self.enter(|_| Stage::Resting);
        }
        let Some(play) = &mut self.play else { return };
        let (key, error) = match lost {
            Lost::Song(error) => {
                self.songs.put_missing(play.track);
                ("playback.gone", error)
            }
            Lost::Versions(error) => match preferred_error(play.error.take(), error, cfg!(target_os = "android")) {
                Some(error) => ("playback.skipped", error),
                None => (
                    "playback.nobody-has",
                    CoreError::new(ErrorCode::NotFound, "no source has this song"),
                ),
            },
        };
        if error.retryable && play.heard_since.is_some() {
            // It played until now, so there is nothing wrong with it. All of its versions can be tried again.
            play.tried.clear();
            play.error = None;
            return self.cut_off();
        }
        // Media3 has already tried alternate versions. Keep the selected entry
        // on a source-wide failure and let Play retry it with fresh credentials.
        if cfg!(target_os = "android") && source_failure(&error) {
            self.drop_ahead();
            self.end_play(Over::Stopped);
            self.out.push(Effect::Report(error.clone()));
            return self.enter(|_| Stage::Failed(error));
        }
        self.give_up(key, error);
    }

    /// Nobody can play the current song.
    fn give_up(&mut self, key: &str, error: CoreError) {
        let Some(track) = self.play.as_ref().map(|play| play.track) else {
            return;
        };
        self.failures += 1;
        if self.failures >= MOST_FAILURES {
            self.end_play(Over::Stopped);
            self.say(NoticeLevel::Error, "playback.gave-up");
            return self.enter(|_| Stage::Failed(error));
        }
        self.end_play(Over::Left);
        let until = self.around.until;
        let can_skip = !until.this_song && (!until.this_queue || self.entries.behind().next().is_some());
        let goes_on = can_skip && self.entries.skip();
        let key = if key == "playback.skipped" && !goes_on {
            "playback.unplayable"
        } else {
            key
        };
        let notice = self.about(key, track);
        self.out.push(Effect::Say(Box::new(notice)));
        if goes_on {
            return self.take_up(0);
        }
        if let Some(play) = &mut self.play {
            play.error = Some(error);
        }
        if until.this_song {
            self.rest();
        } else {
            self.enter(|_| Stage::RunningOut);
        }
    }

    // ---- a source that has gone silent

    /// The song pauses where it is. It goes on when its source answers again.
    fn cut_off(&mut self) {
        self.turn(false);
        let mono_ms = self.around.mono_ms;
        let Some(play) = &mut self.play else { return };
        let of_the_load = play.stage.load().map(|load| load.found.version.source);
        let Some(source) = of_the_load.or(play.version.map(|(_, source)| source)) else {
            return;
        };
        let is_news = play.silent_since.is_none();
        play.silent_since = play.silent_since.or(Some(mono_ms));
        // Perhaps only this one connection is dead, so the first question comes at once.
        let next_check = if is_news { mono_ms } else { mono_ms + CHECK_MS };
        self.enter(|load| {
            Stage::CutOff(CutOff {
                load,
                source,
                next_check,
                checking: None,
            })
        });
        if is_news {
            self.say(NoticeLevel::Warning, "playback.cut-off");
        }
    }

    /// The backend has given up on a song that was waiting. That changes nothing: its source is still asked.
    fn keep_waiting(&mut self) {
        let Some(play) = &mut self.play else { return };
        if let Stage::CutOff(cut) = &mut play.stage
            && let Some(load) = cut.load.take()
        {
            play.heard_ms = play.heard_ms.saturating_add(load.heard_ms);
        }
    }

    fn waits_for_source(&mut self) -> Option<&mut CutOff> {
        match &mut self.play.as_mut()?.stage {
            Stage::CutOff(cut) => Some(cut),
            _ => None,
        }
    }

    /// The moment has come that [`alarm`](Self::alarm) has named.
    pub(super) fn ring(&mut self) {
        let mono_ms = self.around.mono_ms;
        let waits_since = self
            .load()
            .filter(|load| load.download_percent.is_none())
            .and_then(|load| load.waiting_since);
        if self.wish == Wish::Play
            && matches!(self.stage(), Some(Stage::Loaded(_)))
            && waits_since.is_some_and(|since| mono_ms >= since + TOO_LONG_MS)
        {
            self.cut_off();
        }
        let Some(cut) = self.waits_for_source() else { return };
        if cut.checking.is_some() || mono_ms < cut.next_check {
            return;
        }
        let source = cut.source;
        let silent_since = self.play.as_ref().and_then(|play| play.silent_since);
        if silent_since.is_some_and(|since| mono_ms >= since + PATIENCE_MS) {
            return self.pause();
        }
        let job = self.ask(Question::Health(source));
        if let Some(cut) = self.waits_for_source() {
            cut.checking = Some(job);
        }
    }

    /// The answer of the source.
    pub(super) fn checked(&mut self, job: u64, is_back: bool) {
        let next_check = self.around.mono_ms + CHECK_MS;
        let Some(cut) = self.waits_for_source() else { return };
        if cut.checking != Some(job) {
            return;
        }
        cut.checking = None;
        cut.next_check = next_check;
        if is_back {
            self.find(); // the old connection is dead, and its address may be too
        }
    }

    /// When the player wants to be woken, although nothing happens until then.
    pub fn alarm(&self) -> Option<u64> {
        if self.wish != Wish::Play {
            return None;
        }
        match self.stage()? {
            Stage::Resting => Some(self.not_before),
            Stage::Loaded(load) if load.download_percent.is_none() => {
                load.waiting_since.map(|since| since + TOO_LONG_MS)
            }
            Stage::CutOff(cut) if cut.checking.is_none() => Some(cut.next_check),
            _ => None,
        }
    }

    // ---- what the user reads

    pub(super) fn say(&mut self, level: NoticeLevel, key: &str) {
        self.out.push(Effect::Say(Box::new(notice(level, key))));
    }

    /// Something about a song, with its title.
    pub(super) fn about(&self, key: &str, track: TrackId) -> Notice {
        let title = self.songs.get(track).map(|song| song.title.clone());
        let mut notice = notice(NoticeLevel::Warning, key);
        notice.args.insert("title".into(), title.unwrap_or_default());
        notice
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_alternate_does_not_hide_a_login_failure() {
        let auth = CoreError::new(ErrorCode::Unauthorized, "login");
        let gone = CoreError::new(ErrorCode::NotFound, "gone");
        assert_eq!(
            preferred_error(Some(auth.clone()), Some(gone.clone()), true),
            Some(auth.clone())
        );
        assert_eq!(preferred_error(Some(auth), Some(gone.clone()), false), Some(gone));
    }

    #[test]
    fn a_phone_should_preserve_the_queue_on_source_failures() {
        for code in [
            ErrorCode::Unauthorized,
            ErrorCode::PermissionDenied,
            ErrorCode::Offline,
            ErrorCode::Timeout,
            ErrorCode::Certificate { sha256: String::new() },
            ErrorCode::RateLimited { retry_after_ms: None },
        ] {
            assert!(source_failure(&CoreError::new(code, "source")));
        }
        for code in [ErrorCode::NotFound, ErrorCode::MediaUnplayable, ErrorCode::Corrupt] {
            assert!(!source_failure(&CoreError::new(code, "track")));
        }
    }
}
