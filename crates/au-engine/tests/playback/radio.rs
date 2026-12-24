//! A backend that is slow to tell what it does, runs dry, and finds broken files. What it is really doing is always
//! known here, so a test can compare it with what the screens show.

use std::collections::{BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::audio::{
    AmbientLayer, AudioBackend, AudioEvent, AudioEvents, DspSettings, OutputDevice, PcmTap, PlayItem, PlayToken, Span,
};
use au_contracts::engine::Slices;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::provider::StreamSource;
use au_contracts::rt::Runtime;
use au_testkit::FakeRuntime;

pub struct Radio {
    rt: Arc<FakeRuntime>,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    ears: Option<Arc<dyn AudioEvents>>,
    /// What the user sees. With them it looks whether the player loads what it shows.
    screens: Option<Slices>,
    /// The names of files that nobody can play.
    broken: BTreeSet<String>,
    deck: Option<Deck>,
    next: Option<PlayItem>,
    dsp: DspSettings,
    /// The engine does not know this yet. The oldest first.
    untold: VecDeque<AudioEvent>,
    newest: u64,
}

struct Deck {
    item: PlayItem,
    ms: f64,
    heard_ms: f64,
    at_mono_ms: u64,
    runs: bool,
    /// Nothing comes from the source any more.
    dry: bool,
    seq: u32,
}

/// What comes out of the loudspeakers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    pub song: TrackId,
    /// It would play, but has nothing to play.
    pub dry: bool,
}

impl Deck {
    fn new(item: PlayItem, start_ms: u32, runs: bool, at_mono_ms: u64) -> Self {
        Self {
            ms: f64::from(start_ms),
            heard_ms: 0.0,
            at_mono_ms,
            runs,
            dry: false,
            seq: 0,
            item,
        }
    }

    fn end_ms(&self) -> f64 {
        f64::from(self.item.duration_ms)
    }

    /// Plays until now, but not past its end.
    fn go_on(&mut self, mono_ms: u64, speed: f32) {
        if self.runs && !self.dry {
            let since = (mono_ms - self.at_mono_ms) as f64 * f64::from(speed);
            let ms = since.min(self.end_ms() - self.ms);
            self.ms += ms;
            self.heard_ms += ms;
        }
        self.at_mono_ms = mono_ms;
    }

    fn position(&self) -> AudioEvent {
        AudioEvent::Position {
            token: self.item.token,
            seq: self.seq,
            ms: self.ms as u32,
            at_mono_ms: self.at_mono_ms,
            heard_ms: self.heard_ms as u32,
        }
    }
}

impl State {
    /// Every load has a name of its own.
    fn meet(&mut self, item: &PlayItem) {
        assert!(item.token.0 > self.newest, "{:?} is not new", item.token);
        self.newest = item.token.0;
    }

    /// Opens a file, or finds out that nobody can.
    fn opens(&mut self, item: &PlayItem) -> bool {
        let StreamSource::File { path } = &item.source else {
            panic!("these servers only have files");
        };
        let opens = !self.broken.contains(path.trim_start_matches("/music/"));
        self.untold.push_back(if opens {
            AudioEvent::Loaded {
                token: item.token,
                format: item.format,
                duration_ms: item.duration_ms,
            }
        } else {
            failed(item.token, ErrorCode::MediaUnplayable)
        });
        opens
    }
}

fn failed(token: PlayToken, code: ErrorCode) -> AudioEvent {
    let error = CoreError::new(code, "it does not play");
    AudioEvent::Failed { token, error }
}

fn turned(token: PlayToken, on: bool) -> AudioEvent {
    if on {
        AudioEvent::Started { token }
    } else {
        AudioEvent::Paused { token }
    }
}

impl Radio {
    pub fn new(rt: Arc<FakeRuntime>) -> Arc<Self> {
        let state = Mutex::default();
        Arc::new(Self { rt, state })
    }

    /// From now on it looks whether these show what is loaded.
    pub fn watch(&self, screens: Slices) {
        self.now().screens = Some(screens);
    }

    pub fn breaks(&self, file: &str) {
        self.now().broken.insert(file.into());
    }

    /// Everything as it is at this moment.
    fn now(&self) -> MutexGuard<'_, State> {
        let mono_ms = self.rt.mono_ms();
        // Also after a check in here has failed: the test looks for that itself and says more about it.
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let speed = state.dsp.speed;
        if let Some(deck) = &mut state.deck {
            deck.go_on(mono_ms, speed);
        }
        state
    }

    // ---- what a test can see

    pub fn sounds(&self) -> Option<Sound> {
        let state = self.now();
        let deck = state.deck.as_ref().filter(|deck| deck.runs)?;
        Some(Sound {
            song: deck.item.track,
            dry: deck.dry,
        })
    }

    /// What will follow without a gap.
    pub fn follows(&self) -> Option<TrackId> {
        let state = self.now();
        state.deck.as_ref()?;
        state.next.as_ref().map(|item| item.track)
    }

    /// Tells the engine about so much of what has happened. `false`: there was nothing to tell.
    pub fn tell(&self, most: usize) -> bool {
        let mut state = self.now();
        let count = most.min(state.untold.len());
        let news: Vec<AudioEvent> = state.untold.drain(..count).collect();
        let ears = state.ears.clone();
        drop(state);
        let Some(ears) = ears else { return false };
        news.into_iter().for_each(|event| ears.on(event));
        count > 0
    }

    // ---- what happens to it

    /// Says where it is, and goes on when a song is over.
    pub fn tick(&self) {
        let mut state = self.now();
        let state = &mut *state;
        let Some(deck) = state.deck.as_ref().filter(|deck| deck.runs) else {
            return;
        };
        if deck.ms < deck.end_ms() {
            state.untold.push_back(deck.position());
            return;
        }
        let (from, heard_ms, mono_ms) = (deck.item.token, deck.heard_ms as u32, deck.at_mono_ms);
        let next = state.next.take();
        state.untold.push_back(match &next {
            Some(item) => AudioEvent::Advanced {
                from,
                to: item.token,
                heard_ms,
            },
            None => AudioEvent::Ended { token: from, heard_ms },
        });
        state.deck = next.map(|item| Deck::new(item, 0, true, mono_ms));
    }

    /// The song is nearly over.
    pub fn hurry(&self) {
        let mut state = self.now();
        if let Some(deck) = &mut state.deck {
            deck.ms = deck.end_ms() - 1.0;
        }
    }

    pub fn dry(&self, on: bool) {
        let mut state = self.now();
        let deck = state.deck.as_mut().filter(|deck| deck.dry != on);
        let token = deck.map(|deck| {
            deck.dry = on;
            deck.item.token
        });
        let news = token.map(|token| AudioEvent::Waiting { token, on });
        state.untold.extend(news);
    }

    /// It cannot go on with what it plays.
    pub fn fail(&self, code: ErrorCode) {
        let mut state = self.now();
        if let Some(deck) = state.deck.take() {
            state.next = None;
            state.untold.push_back(failed(deck.item.token, code));
        }
    }

    /// It cannot play what it was given for later.
    pub fn fail_next(&self, code: ErrorCode) {
        let mut state = self.now();
        if let Some(item) = state.next.take() {
            state.untold.push_back(failed(item.token, code));
        }
    }

    /// Nobody in the engine has asked for it: a phone call, or the buttons of the system.
    pub fn turn(&self, on: bool) {
        let mut state = self.now();
        let token = state.deck.as_mut().map(|deck| {
            deck.runs = on;
            deck.item.token
        });
        state.untold.extend(token.map(|token| turned(token, on)));
    }

    /// Some backends say first that they have paused, others leave it at this.
    pub fn lose_output(&self, says_so: bool) {
        if says_so {
            self.turn(false);
        } else if let Some(deck) = &mut self.now().deck {
            deck.runs = false;
        }
        let device = "headphones".into();
        self.now().untold.push_back(AudioEvent::OutputLost { device });
    }

    /// Something about a song that was over long ago.
    pub fn old_news(&self, kind: u32) {
        let mut state = self.now();
        let Some(deck) = &state.deck else { return };
        let token = PlayToken(deck.item.token.0 - 1);
        state.untold.push_back(match kind {
            0 => AudioEvent::Position {
                token,
                seq: 99,
                ms: 0,
                at_mono_ms: 0,
                heard_ms: 0,
            },
            1 => AudioEvent::Ended { token, heard_ms: 1 },
            2 => failed(token, ErrorCode::MediaUnplayable),
            3 => turned(token, false),
            4 => turned(token, true),
            _ => AudioEvent::Waiting { token, on: true },
        });
    }
}

impl AudioBackend for Radio {
    fn start(&self, events: Arc<dyn AudioEvents>) {
        self.now().ears = Some(events);
    }

    fn load(&self, item: PlayItem, start_ms: u32, autoplay: bool) {
        let mut state = self.now();
        state.meet(&item);
        if let Some(screens) = &state.screens {
            let shown = screens.playback.borrow().track.as_ref().map(|track| track.id);
            assert_eq!(shown, Some(item.track), "it loads another song than the current one");
        }
        assert!(start_ms <= item.duration_ms, "{start_ms} is behind the end");
        assert_eq!(item.mix, None, "nothing is there that it could be blended into");
        state.next = None;
        state.deck = None;
        if !state.opens(&item) {
            return;
        }
        if autoplay {
            state.untold.push_back(turned(item.token, true));
        }
        state.deck = Some(Deck::new(item, start_ms, autoplay, self.rt.mono_ms()));
    }

    fn preload_next(&self, item: Option<PlayItem>) {
        let mut state = self.now();
        state.next = None;
        if let Some(item) = item {
            state.meet(&item);
            state.next = state.opens(&item).then_some(item);
        }
    }

    fn play(&self) {
        self.turn(true);
    }

    fn pause(&self) {
        self.turn(false);
    }

    fn stop(&self) {
        let mut state = self.now();
        state.deck = None;
        state.next = None;
    }

    fn seek(&self, token: PlayToken, ms: u32, seq: u32) {
        let mut state = self.now();
        let news = state.deck.as_mut().filter(|deck| deck.item.token == token).map(|deck| {
            deck.ms = f64::from(ms).min(deck.end_ms());
            deck.seq = seq;
            deck.position()
        });
        state.untold.extend(news);
    }

    fn set_dsp(&self, dsp: DspSettings) {
        self.now().dsp = dsp;
    }

    fn set_loop(&self, _: Option<Span>) {}

    fn set_ambient(&self, _: Vec<AmbientLayer>) {}

    fn sound(&self, _: String, _: f32) {}

    fn set_output(&self, _: Option<String>) {}

    fn outputs(&self) -> Vec<OutputDevice> {
        Vec::new()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        None
    }
}
