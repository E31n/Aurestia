//! The time of the song as the screens see it.

use au_contracts::audio::Span;

/// The backend may say more often where it is. Nobody has to know.
const EVERY_MS: u64 = 250;
/// Further ahead than this is no inaccuracy any more. Then the backend is right, even when the time has to jump back.
const WRONG_MS: u32 = 2_000;

/// It counts like [`PlaybackSlice::position_at`](au_contracts::engine::PlaybackSlice::position_at), which every screen
/// uses between two slices.
///
/// By itself the time never goes back. When the screens were a little ahead of the sound, it stands still until the
/// sound is there as well: then `at_mono_ms` lies that far ahead.
#[derive(Clone, Copy, Debug)]
pub struct Clock {
    pub ms: u32,
    pub at_mono_ms: u64,
    /// How long the song is. 0: nobody knows yet.
    pub end_ms: u32,
    runs: bool,
    speed: f32,
    range: Option<Span>,
    /// From this moment on the backend may correct it again.
    due_mono_ms: u64,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            ms: 0,
            at_mono_ms: 0,
            end_ms: 0,
            runs: false,
            speed: 1.0,
            range: None,
            due_mono_ms: 0,
        }
    }
}

impl Clock {
    pub fn at(&self, mono_ms: u64) -> u32 {
        if !self.runs {
            return self.ms;
        }
        let since = mono_ms.saturating_sub(self.at_mono_ms) as f64 * f64::from(self.speed);
        let position = f64::from(self.ms) + since;
        // Pause, speed changes and session saves must agree with PlaybackSlice::position_at between reports.
        if let Some(Span { start_ms, end_ms }) = self.range
            && start_ms < end_ms
            && end_ms <= self.end_ms
            && self.ms <= end_ms
            && position >= f64::from(end_ms)
        {
            let offset = (position - f64::from(end_ms)) % f64::from(end_ms - start_ms);
            return start_ms + offset as u32;
        }
        (position as u32).min(self.end_ms.max(self.ms))
    }

    pub fn set_loop(&mut self, range: Option<Span>, mono_ms: u64) {
        if self.range != range {
            if self.range.is_some() {
                self.fix(mono_ms);
            }
            self.range = range;
        }
    }

    /// Now the song is here, because it begins or somebody wants to hear this place.
    pub fn set(&mut self, ms: u32, mono_ms: u64) {
        self.ms = ms;
        self.at_mono_ms = mono_ms;
        self.due_mono_ms = mono_ms;
    }

    /// Goes, or stands still where it is.
    pub fn run(&mut self, runs: bool, mono_ms: u64) {
        if runs != self.runs {
            self.fix(mono_ms);
            self.runs = runs;
        }
    }

    pub fn set_speed(&mut self, speed: f32, mono_ms: u64) {
        self.fix(mono_ms);
        self.speed = speed;
    }

    /// The backend says where it was a moment ago. `loops`: that may well be further back than the last time.
    pub fn hear(&mut self, ms: u32, at_mono_ms: u64, mono_ms: u64, loops: bool) {
        if mono_ms < self.due_mono_ms {
            return;
        }
        self.due_mono_ms = mono_ms + EVERY_MS;
        let said = Self {
            ms,
            at_mono_ms,
            ..*self
        };
        let ahead = self.at(mono_ms).saturating_sub(said.at(mono_ms));
        let believe = ahead == 0 || ahead > WRONG_MS || loops;
        if !self.runs {
            // The moment means nothing while it stands still, and a slice that stays the same wakes nobody.
            if believe {
                self.ms = ms;
            }
        } else if believe {
            *self = said;
        } else {
            self.fix(mono_ms);
            self.at_mono_ms += (f64::from(ahead) / f64::from(self.speed)).ceil() as u64;
        }
    }

    /// The same time, counted from this moment on.
    fn fix(&mut self, mono_ms: u64) {
        self.ms = self.at(mono_ms);
        self.at_mono_ms = mono_ms;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn running(ms: u32, mono_ms: u64) -> Clock {
        let mut clock = Clock {
            end_ms: 200_000,
            ..Clock::default()
        };
        clock.set(ms, mono_ms);
        clock.run(true, mono_ms);
        clock
    }

    #[test]
    fn it_waits_for_the_sound_instead_of_jumping_back() {
        let mut clock = running(10_000, 0);
        assert_eq!(clock.at(1_000), 11_000);
        // 40 ms behind what the screens show.
        clock.hear(10_950, 990, 1_000, false);
        assert_eq!([1_000, 1_040, 1_100].map(|now| clock.at(now)), [11_000, 11_000, 11_060]);

        // Much too far ahead: something has gone wrong, and the backend knows better.
        clock.hear(5_000, 2_000, 2_000, false);
        assert_eq!(clock.at(2_100), 5_100);
    }

    #[test]
    fn it_listens_four_times_a_second() {
        let mut clock = running(0, 0);
        let mut changes = 0;
        for now in (0..10_000).step_by(20) {
            let before = (clock.ms, clock.at_mono_ms);
            clock.hear(now as u32, now, now, false);
            changes += u32::from(before != (clock.ms, clock.at_mono_ms));
        }
        assert!((35..=40).contains(&changes), "{changes} in ten seconds");
    }

    #[test]
    fn a_loop_goes_back_at_once() {
        let mut clock = running(30_000, 0);
        clock.hear(29_000, 500, 500, true);
        assert_eq!(clock.at(500), 29_000);
    }

    #[test]
    fn it_ends_with_the_song() {
        let mut clock = running(199_000, 0);
        assert_eq!(clock.at(5_000), 200_000);
        clock.run(false, 5_000);
        assert_eq!((clock.ms, clock.at(9_000)), (200_000, 200_000));
        clock.end_ms = 0;
        clock.set(3_000, 9_000);
        clock.run(true, 9_000);
        assert_eq!(
            clock.at(10_000),
            3_000,
            "nobody knows how long it is, so nobody guesses"
        );
    }
}
