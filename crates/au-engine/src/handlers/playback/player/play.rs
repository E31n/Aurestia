//! One play of a song: what it consists of, how it begins and how it ends.

use au_contracts::audio::{PlayToken, Span};
use au_contracts::engine::PlayStatus;
use au_contracts::error::CoreError;
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::model::AudioFormat;

use super::Player;
use super::ahead::Next;
use crate::handlers::playback::find::{Found, Search};
use crate::handlers::playback::message::{Effect, Question};
use crate::spine::Event;

/// The versions of so many loads are remembered: a stream can be stored completely after its song is over.
const REMEMBERED: usize = 16;

/// What the user wants. The backend and the source may need a while for it, or have other plans.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wish {
    Play,
    Pause,
    #[default]
    Stop,
}

/// It begins when a song becomes the current one and is over when something else does, when it is stopped, or at its
/// end. In between it may need several loads.
pub struct Play {
    pub id: u64,
    /// The name of its entry in the queue.
    pub entry: u32,
    pub track: TrackId,
    pub stage: Stage,
    /// Versions that did not work.
    pub tried: Vec<VersionId>,
    /// What was wrong with the last one of them.
    pub error: Option<CoreError>,
    /// The version that was heard last, and where it came from.
    pub version: Option<(VersionId, SourceId)>,
    /// Since when it is heard. Everybody knows about it by then, so everybody has to hear of its end: whoever tells them
    /// takes this away.
    pub heard_since: Option<UnixMs>,
    /// How much was heard of the loads before this one.
    pub heard_ms: u32,
    pub over: Option<Over>,
    /// Somebody looks for the version that the user has picked. Until then the old one plays on.
    pub switching: Option<u64>,
    /// Since when its source gives nothing.
    pub silent_since: Option<u64>,
}

/// Why a play is over, and so what "play" means after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// It came to its end.
    Finished,
    /// Something else came before that.
    Left,
    /// Who presses play again wants to hear this song.
    Stopped,
}

/// Where a play stands. It only changes in [`Player::enter`].
#[derive(Default)]
pub enum Stage {
    /// Nobody has done anything for it yet, or it is over.
    #[default]
    Resting,
    /// It is over, and nobody knows yet what comes after it.
    RunningOut,
    /// Somebody looks for something that can be played.
    Finding { job: u64 },
    /// The backend has it.
    Loaded(Load),
    /// Its source has gone silent. It pauses and goes on by itself when the source is back.
    CutOff(CutOff),
    /// Nothing of it can be played.
    Failed(CoreError),
}

/// What the backend has in its hands.
pub struct Load {
    pub token: PlayToken,
    pub found: Box<Found>,
    pub format: AudioFormat,
    /// It is open. From now on there is time for the song after it.
    pub open: bool,
    /// The backend has said that it plays.
    pub runs: bool,
    /// It has paused without being asked, for a phone call or because its output is gone.
    pub paused_itself: bool,
    /// What the backend was asked for and has not confirmed yet. What it says until then is from before.
    pub asked: Option<bool>,
    /// There is nothing to play since this moment.
    pub waiting_since: Option<u64>,
    /// The number of the last seek.
    pub seq: u32,
    pub heard_ms: u32,
    pub buffered: Vec<Span>,
}

pub struct CutOff {
    /// The backend may still get something for it. `None`: it has given up.
    pub load: Option<Load>,
    pub source: SourceId,
    pub next_check: u64,
    /// Somebody asks the source right now.
    pub checking: Option<u64>,
}

impl Play {
    fn new(id: u64, entry: u32, track: TrackId) -> Self {
        Self {
            id,
            entry,
            track,
            stage: Stage::Resting,
            tried: Vec::new(),
            error: None,
            version: None,
            heard_since: None,
            heard_ms: 0,
            over: None,
            switching: None,
            silent_since: None,
        }
    }
}

impl Stage {
    /// For the log.
    fn name(&self) -> &'static str {
        match self {
            Self::Resting => "resting",
            Self::RunningOut => "running out",
            Self::Finding { .. } => "finding",
            Self::Loaded(_) => "loaded",
            Self::CutOff(_) => "cut off",
            Self::Failed(_) => "failed",
        }
    }

    pub fn load(&self) -> Option<&Load> {
        match self {
            Self::Loaded(load) => Some(load),
            Self::CutOff(cut) => cut.load.as_ref(),
            _ => None,
        }
    }

    pub fn load_mut(&mut self) -> Option<&mut Load> {
        match self {
            Self::Loaded(load) => Some(load),
            Self::CutOff(cut) => cut.load.as_mut(),
            _ => None,
        }
    }

    /// What is left of it: the load, and the number of what somebody still works on.
    fn take_apart(self) -> (Option<Load>, Option<u64>) {
        match self {
            Self::Loaded(load) => (Some(load), None),
            Self::CutOff(cut) => (cut.load, cut.checking),
            Self::Finding { job } => (None, Some(job)),
            Self::Resting | Self::RunningOut | Self::Failed(_) => (None, None),
        }
    }
}

impl Load {
    pub fn new(token: PlayToken, found: Box<Found>, autoplay: bool) -> Self {
        Self {
            token,
            format: found.format(),
            found,
            open: false,
            runs: false,
            paused_itself: false,
            asked: autoplay.then_some(true),
            waiting_since: None,
            seq: 0,
            heard_ms: 0,
            buffered: Vec::new(),
        }
    }

    /// The backend went on to it by itself, so it plays already.
    pub fn following(token: PlayToken, found: Box<Found>, format: Option<AudioFormat>) -> Self {
        let load = Self::new(token, found, false);
        Self {
            format: format.unwrap_or(load.format),
            open: true,
            runs: true,
            ..load
        }
    }

    /// Whether it will play once the backend has done everything it was asked for.
    fn will_run(&self) -> bool {
        self.asked.unwrap_or(self.runs)
    }
}

// ---- where it stands ----------------------------------------------------------------------------------------

impl Player {
    pub(super) fn stage(&self) -> Option<&Stage> {
        self.play.as_ref().map(|play| &play.stage)
    }

    pub(super) fn load(&self) -> Option<&Load> {
        self.stage().and_then(Stage::load)
    }

    /// Nothing when the token is an old one: what the backend says about it is old as well.
    pub(super) fn load_of(&mut self, token: PlayToken) -> Option<&mut Load> {
        let load = self.play.as_mut()?.stage.load_mut()?;
        (load.token == token).then_some(load)
    }

    pub fn status(&self) -> PlayStatus {
        let Some(play) = &self.play else {
            return PlayStatus::Idle;
        };
        match (&play.stage, self.wish) {
            (Stage::Failed(_), _) => PlayStatus::Failed,
            (Stage::CutOff(_), _) | (_, Wish::Pause) => PlayStatus::Paused,
            (_, Wish::Stop) => PlayStatus::Idle,
            (Stage::Loaded(load), Wish::Play) if load.waiting_since.is_some() => PlayStatus::Buffering,
            (Stage::Loaded(load), Wish::Play) if load.runs => PlayStatus::Playing,
            (_, Wish::Play) if play.heard_since.is_some() => PlayStatus::Buffering,
            (_, Wish::Play) => PlayStatus::Loading,
        }
    }
}

// ---- how it goes on -----------------------------------------------------------------------------------------

impl Player {
    /// The next stage of the current play. What somebody still worked on for the old one is called off, and what was
    /// heard of a load that goes is added up.
    pub(super) fn enter(&mut self, next: impl FnOnce(Option<Load>) -> Stage) {
        let Some(play) = &mut self.play else { return };
        let old = std::mem::take(&mut play.stage);
        let from = old.name();
        let (load, job) = old.take_apart();
        let heard = load.as_ref().map(|load| (load.token, load.heard_ms));
        play.stage = next(load);
        if let Some((token, heard_ms)) = heard
            && play.stage.load().is_none_or(|load| load.token != token)
        {
            play.heard_ms = play.heard_ms.saturating_add(heard_ms);
        }
        let called_off = [job, play.switching.take()];
        self.out.extend(called_off.into_iter().flatten().map(Effect::Forget));
        tracing::debug!(play = play.id, from, to = play.stage.name(), "the player");
    }

    /// The current entry of the queue, from `ms` on: now, or when somebody wants to hear it. What was there before it
    /// is over.
    pub(super) fn take_up(&mut self, ms: u32) {
        self.end_play(Over::Left);
        self.ahead.forget_song();
        let current = self
            .entries
            .current()
            .map(|(entry, song)| (entry, song.track, song.duration_ms));
        self.play = current.map(|(entry, track, _)| Play::new(self.last_play + 1, entry, track));
        self.clock.set(ms, self.around.mono_ms);
        self.clock.end_ms = current.map_or(0, |(_, _, duration_ms)| duration_ms);
        if self.play.is_some() {
            self.last_play += 1;
        } else {
            self.wish = Wish::Stop;
        }
    }

    /// For good. Whoever was told of its beginning is told of its end, once.
    pub(super) fn end_play(&mut self, over: Over) {
        if self.play.as_ref().is_none_or(|play| play.over.is_some()) {
            return;
        }
        self.enter(|_| Stage::Resting);
        if over == Over::Finished {
            self.failures = 0;
        }
        let Some(play) = &mut self.play else { return };
        play.over = Some(over);
        if let Some(started_at) = play.heard_since.take()
            && let Some((version, _)) = play.version
        {
            self.out.push(Effect::Tell(Event::PlayEnded {
                play: play.id,
                track: play.track,
                version,
                started_at,
                heard_ms: play.heard_ms,
                completed: over == Over::Finished,
            }));
        }
    }

    /// Starts the current song when somebody wants to hear it and nobody has done anything for it yet.
    pub(super) fn begin(&mut self) {
        if !self.is_wanted() || self.around.mono_ms < self.not_before {
            return;
        }
        if let Some(over) = self.play.as_ref().and_then(|play| play.over) {
            // It was played already. What stands behind it by now is meant, else the same song once more. Who has moved
            // the seek bar since then wants this one in any case.
            let from_ms = self.clock.ms;
            let goes_on = from_ms == 0
                && match over {
                    Over::Finished => self.entries.finish(),
                    Over::Left => self.entries.skip(),
                    Over::Stopped => false,
                };
            self.take_up(if goes_on { 0 } else { from_ms });
        }
        let Some(play) = &mut self.play else { return };
        match std::mem::take(&mut self.ahead.next) {
            // It was prepared while the song before it was playing.
            Next::Ready(ready) if ready.entry == play.entry && !ready.found.has_expired(self.around.unix_ms) => {
                play.tried = ready.tried;
                if ready.token.is_some() {
                    self.out.push(Effect::Preload(None));
                }
                self.hand_in(ready.found);
            }
            Next::Finding { entry, job, tried, .. } if entry == play.entry => {
                play.tried = tried;
                self.enter(|_| Stage::Finding { job });
            }
            other => {
                self.ahead.next = other;
                self.find();
            }
        }
    }

    /// Whether the current song only waits for somebody to begin.
    pub(super) fn is_wanted(&self) -> bool {
        self.wish == Wish::Play && matches!(self.stage(), Some(Stage::Resting))
    }

    /// Looks for something that can be played, from the place where the song is.
    pub(super) fn find(&mut self) {
        let Some(play) = &self.play else { return };
        let search = Search {
            track: play.track,
            tried: play.tried.clone(),
            prefer: self.picked.get(&play.track).copied(),
            after: None,
        };
        let job = self.ask(Question::Find(search));
        self.enter(|_| Stage::Finding { job });
    }

    /// Gives the backend something to play, in the place of whatever it has.
    pub(super) fn hand_in(&mut self, found: Box<Found>) {
        let token = self.new_token(found.version.id);
        let autoplay = self.wish == Wish::Play;
        self.take_back();
        self.out.push(Effect::Load {
            item: found.item(token, None),
            start_ms: self.clock.at(self.around.mono_ms),
            autoplay,
        });
        self.deck = Some(token);
        self.enter(|_| Stage::Loaded(Load::new(token, found, autoplay)));
    }

    /// Takes away what nobody wants to hear any more.
    pub(super) fn clear_deck(&mut self) {
        if self.deck.is_some() && self.load().is_none() {
            self.deck = None;
            self.take_back();
            self.out.push(Effect::Stop);
        }
    }

    /// The backend shall do what the user wants.
    pub(super) fn obey(&mut self) {
        if matches!(self.stage(), Some(Stage::Loaded(_))) {
            self.turn(self.wish == Wish::Play);
        }
    }

    pub(super) fn turn(&mut self, on: bool) {
        let load = self.play.as_mut().and_then(|play| play.stage.load_mut());
        if let Some(load) = load
            && load.will_run() != on
        {
            load.asked = Some(on);
            self.out.push(if on { Effect::Play } else { Effect::Pause });
        }
    }

    /// The song is heard, for the first time or after a new load.
    pub(super) fn first_sound(&mut self) {
        let Some(play) = &mut self.play else { return };
        let Some(load) = play.stage.load() else { return };
        let version = &load.found.version;
        play.version = Some((version.id, version.source));
        play.error = None;
        if play.heard_since.is_none() {
            play.heard_since = Some(self.around.unix_ms);
            self.out.push(Effect::Tell(Event::PlayStarted {
                play: play.id,
                track: play.track,
                version: version.id,
                at: self.around.unix_ms,
            }));
        }
    }

    pub(super) fn new_token(&mut self, version: VersionId) -> PlayToken {
        self.last_token += 1;
        let token = PlayToken(self.last_token);
        self.versions.truncate(REMEMBERED - 1);
        self.versions.push_front((token, version));
        token
    }
}
