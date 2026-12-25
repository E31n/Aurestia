//! A player without sound that keeps the time of the clock.

use std::sync::{Arc, Mutex};

use au_contracts::audio::{
    AmbientLayer, AudioBackend, AudioEvent, AudioEvents, DspSettings, OutputDevice, PcmTap, PlayItem, PlayToken, Span,
    TapInfo,
};
use au_contracts::rt::Runtime;

use crate::lock;

/// What the engine asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum AudioCall {
    Load {
        item: PlayItem,
        start_ms: u32,
        autoplay: bool,
    },
    Preload(Option<PlayItem>),
    Play,
    Pause,
    Stop,
    Seek {
        token: PlayToken,
        ms: u32,
        seq: u32,
    },
    Dsp(DspSettings),
    Loop(Option<Span>),
    Ambient(Vec<AmbientLayer>),
    Sound {
        path: String,
        volume: f32,
    },
    Output(Option<String>),
}

/// It answers `load`, `play`, `pause` and `seek` with the events of a real player, at once. Everything else a test sends
/// itself: positions with `report_position`, the end with `finish_current`, trouble with `emit`.
pub struct FakeAudio {
    clock: Arc<dyn Runtime>,
    ears: Mutex<Option<Arc<dyn AudioEvents>>>,
    calls: Mutex<Vec<AudioCall>>,
    deck: Mutex<Deck>,
    outputs: Mutex<Vec<OutputDevice>>,
    tap: Mutex<Option<Arc<dyn PcmTap>>>,
}

#[derive(Default)]
struct Deck {
    playing: Option<Playing>,
    next: Option<PlayItem>,
    dsp: DspSettings,
}

struct Playing {
    item: PlayItem,
    runs: bool,
    /// Where it was, and how much of it had been heard, at `at_mono_ms`.
    ms: u32,
    heard_ms: u32,
    at_mono_ms: u64,
    seq: u32,
}

impl Playing {
    fn new(item: PlayItem, ms: u32, runs: bool, at_mono_ms: u64) -> Self {
        Self {
            item,
            runs,
            ms,
            heard_ms: 0,
            at_mono_ms,
            seq: 0,
        }
    }

    /// Lets it play on until now, but not past its end.
    fn go_on(&mut self, mono_ms: u64, speed: f32) {
        if self.runs {
            let since = mono_ms.saturating_sub(self.at_mono_ms) as f64 * f64::from(speed);
            self.hear(since as u32);
        }
        self.at_mono_ms = mono_ms;
    }

    fn hear(&mut self, ms: u32) {
        let ms = ms.min(self.item.duration_ms.saturating_sub(self.ms));
        self.ms += ms;
        self.heard_ms += ms;
    }

    fn position(&self) -> AudioEvent {
        AudioEvent::Position {
            token: self.item.token,
            seq: self.seq,
            ms: self.ms,
            at_mono_ms: self.at_mono_ms,
            heard_ms: self.heard_ms,
        }
    }
}

impl FakeAudio {
    pub fn new(clock: Arc<dyn Runtime>) -> Arc<Self> {
        Arc::new(Self {
            clock,
            ears: Mutex::default(),
            calls: Mutex::default(),
            deck: Mutex::default(),
            outputs: Mutex::default(),
            tap: Mutex::default(),
        })
    }

    /// Everything the engine asked for, oldest first.
    pub fn calls(&self) -> Vec<AudioCall> {
        lock(&self.calls).clone()
    }

    /// Sends an event to whoever `start` named.
    pub fn emit(&self, event: AudioEvent) {
        let ears = lock(&self.ears).clone();
        if let Some(ears) = ears {
            ears.on(event);
        }
    }

    /// Sends the position a real player would send now, if something is loaded.
    pub fn report_position(&self) {
        let position = self.deck(|playing| playing.position());
        position.into_iter().for_each(|event| self.emit(event));
    }

    /// Plays the rest of the song at once. Then the preloaded one follows, or it ends.
    pub fn finish_current(&self) {
        let finished = self.deck(|playing| {
            playing.hear(u32::MAX);
            (playing.item.token, playing.heard_ms)
        });
        let Some((from, heard_ms)) = finished else { return };
        let mono_ms = self.clock.mono_ms();
        let mut deck = lock(&self.deck);
        let next = deck.next.take();
        let to = next.as_ref().map(|item| item.token);
        deck.playing = next.map(|item| Playing::new(item, 0, true, mono_ms));
        drop(deck);
        self.emit(match to {
            Some(to) => AudioEvent::Advanced { from, to, heard_ms },
            None => AudioEvent::Ended { token: from, heard_ms },
        });
    }

    pub fn set_outputs(&self, devices: Vec<OutputDevice>) {
        lock(&self.outputs).clone_from(&devices);
        self.emit(AudioEvent::OutputsChanged { devices });
    }

    pub fn set_tap(&self, tap: Option<Arc<dyn PcmTap>>) {
        *lock(&self.tap) = tap;
    }

    fn note(&self, call: AudioCall) {
        lock(&self.calls).push(call);
    }

    /// Looks at the loaded song as it is now.
    fn deck<T>(&self, look: impl FnOnce(&mut Playing) -> T) -> Option<T> {
        let mono_ms = self.clock.mono_ms();
        let mut deck = lock(&self.deck);
        let speed = deck.dsp.speed;
        deck.playing.as_mut().map(|playing| {
            playing.go_on(mono_ms, speed);
            look(playing)
        })
    }

    fn turn(&self, on: bool) {
        let token = self.deck(|playing| {
            playing.runs = on;
            playing.item.token
        });
        let Some(token) = token else { return };
        self.emit(if on {
            AudioEvent::Started { token }
        } else {
            AudioEvent::Paused { token }
        });
    }
}

impl AudioBackend for FakeAudio {
    fn start(&self, events: Arc<dyn AudioEvents>) {
        *lock(&self.ears) = Some(events);
    }

    fn load(&self, item: PlayItem, start_ms: u32, autoplay: bool) {
        self.note(AudioCall::Load {
            item: item.clone(),
            start_ms,
            autoplay,
        });
        let loaded = AudioEvent::Loaded {
            token: item.token,
            format: item.format,
            duration_ms: item.duration_ms,
        };
        let playing = Playing::new(item, start_ms, false, self.clock.mono_ms());
        let mut deck = lock(&self.deck);
        deck.playing = Some(playing);
        deck.next = None;
        drop(deck);
        self.emit(loaded);
        if autoplay {
            self.turn(true);
        }
    }

    fn preload_next(&self, item: Option<PlayItem>) {
        lock(&self.deck).next.clone_from(&item);
        self.note(AudioCall::Preload(item));
    }

    fn play(&self) {
        self.note(AudioCall::Play);
        self.turn(true);
    }

    fn pause(&self) {
        self.note(AudioCall::Pause);
        self.turn(false);
    }

    fn stop(&self) {
        self.note(AudioCall::Stop);
        let mut deck = lock(&self.deck);
        deck.playing = None;
        deck.next = None;
    }

    fn seek(&self, token: PlayToken, ms: u32, seq: u32) {
        self.note(AudioCall::Seek { token, ms, seq });
        let position = self.deck(|playing| {
            (playing.item.token == token).then(|| {
                playing.ms = ms.min(playing.item.duration_ms);
                playing.seq = seq;
                playing.position()
            })
        });
        position.flatten().into_iter().for_each(|event| self.emit(event));
    }

    fn set_dsp(&self, dsp: DspSettings) {
        self.note(AudioCall::Dsp(dsp.clone()));
        self.deck(|_| ()); // until now it played at the old speed
        lock(&self.deck).dsp = dsp;
    }

    fn set_loop(&self, range: Option<Span>) {
        self.note(AudioCall::Loop(range));
    }

    fn set_ambient(&self, layers: Vec<AmbientLayer>) {
        self.note(AudioCall::Ambient(layers));
    }

    fn sound(&self, path: String, volume: f32) {
        self.note(AudioCall::Sound { path, volume });
    }

    fn set_output(&self, device: Option<String>) {
        self.note(AudioCall::Output(device));
    }

    fn outputs(&self) -> Vec<OutputDevice> {
        lock(&self.outputs).clone()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        lock(&self.tap).clone()
    }
}

/// Takes the place of the engine and keeps every event.
#[derive(Default)]
pub struct FakeEars {
    heard: Mutex<Vec<AudioEvent>>,
}

impl FakeEars {
    pub fn new() -> Arc<Self> {
        Arc::default()
    }

    /// What came since the last time.
    pub fn take(&self) -> Vec<AudioEvent> {
        std::mem::take(&mut lock(&self.heard))
    }
}

impl AudioEvents for FakeEars {
    fn on(&self, event: AudioEvent) {
        lock(&self.heard).push(event);
    }
}

/// Samples for visualisers.
pub struct FakeTap {
    samples: Vec<f32>,
    sample_rate_hz: u32,
}

impl FakeTap {
    /// These are what is being heard, all the time.
    pub fn playing(samples: Vec<f32>, sample_rate_hz: u32) -> Arc<Self> {
        Arc::new(Self {
            samples,
            sample_rate_hz,
        })
    }
}

impl PcmTap for FakeTap {
    fn latest(&self, out: &mut [f32]) -> TapInfo {
        let written = out.len().min(self.samples.len());
        out[..written].copy_from_slice(&self.samples[self.samples.len() - written..]);
        TapInfo {
            sample_rate_hz: self.sample_rate_hz,
            written: written as u32,
            playing: !self.samples.is_empty(),
        }
    }
}
