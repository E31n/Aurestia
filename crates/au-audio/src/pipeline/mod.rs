//! Device-rate buffers shared by the control task and the sink's producer. No decoder crosses this boundary.

mod clock;
mod farewell;
mod length;
mod render;
mod source;
mod xfade;

use std::sync::Arc;

use au_contracts::audio::{AmbientLayer, AudioEvent, DspSettings, PlayItem, PlayToken};
use au_dsp::ambient::{SOUNDS, fade_frames};
use au_dsp::chain::{Chain, LengthNode};
use au_dsp::silence::is_quiet;

use crate::output::StreamInfo;
use crate::short::Mixer;
use crate::tap::Tap;
use clock::Clock;
pub(crate) use clock::Cursor;
use length::{Stage, Track};
pub(crate) use source::{Batch, Reopen, Source};

fn scale(n: u64, to: u32, from: u32) -> u64 {
    let den = u128::from(from.max(1));
    ((u128::from(n) * u128::from(to) + den / 2) / den).min(u128::from(u64::MAX)) as u64
}

pub(crate) fn frames(time_ms: u32, rate: u32) -> u64 {
    u64::from(time_ms) * u64::from(rate) / 1_000
}

fn ms(n: u64, rate: u32) -> u32 {
    (n.saturating_mul(1_000) / u64::from(rate.max(1))).min(u64::from(u32::MAX)) as u32
}

struct Input {
    track: Track,
    // Keep the incoming side of an album join protected when the next preload changes.
    same_previous: bool,
    data: Batch,
    read: usize,
    start_ms: u32,
    end_ms: u32,
    planned_mix: bool,
    last: Option<u64>,
}

impl Input {
    fn new(item: &PlayItem, same_album: bool) -> Self {
        let track = Track {
            token: item.token,
            gain: item.gain,
            same_album,
        };
        Self {
            track,
            same_previous: same_album,
            data: Batch::default(),
            read: 0,
            start_ms: item.trim.start_ms,
            end_ms: item.trim.end_ms.unwrap_or(item.duration_ms).min(item.duration_ms),
            planned_mix: item.mix.is_some(),
            last: None,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Mode {
    Play,
    Fade,
    Idle,
}

pub(crate) struct Pipeline {
    info: StreamInfo,
    changed: Option<StreamInfo>,
    jump: bool,
    mode: Mode,
    fade_left: usize,
    current: Option<Input>,
    next: Option<Input>,
    crossfade: xfade::Crossfade,
    history: farewell::History,
    farewell: farewell::Farewell,
    // The producer may already be working on the next song while the listener hears the previous one.
    joined: bool,
    draining: bool,
    gate: Stage,
    stretch: Stage,
    chain: Chain,
    /// Only the limiter, at full volume: a muted visualiser still moves with the music.
    monitor: Chain,
    dry: Vec<f32>,
    settings: DspSettings,
    ambient: Vec<AmbientLayer>,
    ambient_tail: usize,
    ambient_until: u64,
    track: Option<Track>,
    scratch: Vec<f32>,
    pub(crate) sounds: Mixer,
    tap: Arc<Tap>,
    clock: Clock,
}

impl Pipeline {
    pub fn new(tap: Arc<Tap>, sounds: Mixer, gate: Box<dyn LengthNode>, stretch: Box<dyn LengthNode>) -> Self {
        let info = StreamInfo {
            sample_rate_hz: 48_000,
            channels: 2,
        };
        let settings = DspSettings::default();
        Self {
            info,
            changed: None,
            jump: true,
            mode: Mode::Idle,
            fade_left: 0,
            current: None,
            next: None,
            crossfade: xfade::Crossfade::default(),
            history: farewell::History::default(),
            farewell: farewell::Farewell::default(),
            joined: false,
            draining: false,
            gate: Stage::new(gate),
            stretch: Stage::new(stretch),
            chain: Chain::new(&settings, info.sample_rate_hz, 2),
            monitor: monitor(info.sample_rate_hz),
            dry: vec![0.0; 4_096],
            settings,
            ambient: Vec::new(),
            ambient_tail: 0,
            ambient_until: 0,
            track: None,
            scratch: vec![0.0; 4_096],
            sounds,
            tap,
            clock: Clock::default(),
        }
    }

    pub fn configure(&mut self, settings: DspSettings) {
        self.gate.configure(&settings, self.info.sample_rate_hz);
        self.stretch.configure(&settings, self.info.sample_rate_hz);
        self.chain.update(&settings);
        self.crossfade
            .configure(&settings, self.scratch.len(), self.info.sample_rate_hz);
        self.sounds.configure(&volume_only(&settings), self.info.sample_rate_hz);
        self.history.configure(&settings, self.info.sample_rate_hz);
        self.settings = settings;
    }

    pub fn pause_mode(&self) -> Mode {
        if self.settings.fade_on_pause && !self.clock.waiting {
            Mode::Fade
        } else {
            Mode::Idle
        }
    }

    pub fn has_ambient(&self) -> bool {
        !self.ambient.is_empty()
    }

    pub fn ambient_busy(&self, now: u64, running: bool) -> bool {
        self.has_ambient() || (running && (self.ambient_tail > 0 || now < self.ambient_until))
    }

    pub fn ambient(&mut self, mut layers: Vec<AmbientLayer>) {
        layers.retain(|l| SOUNDS.contains(&l.sound.as_str()));
        if layers.is_empty() && !self.ambient.is_empty() {
            self.ambient_tail = fade_frames(self.info.sample_rate_hz) as usize;
        }
        self.chain.set_ambient(&layers);
        self.ambient = layers;
    }

    pub fn reset(
        &mut self,
        info: StreamInfo,
        cursor: Option<Cursor>,
        mode: Mode,
        current: Option<&PlayItem>,
        next: Option<&PlayItem>,
    ) {
        let rate = info.sample_rate_hz;
        self.history.clear();
        self.history.configure(&self.settings, rate);
        if self.info != info {
            self.discard_farewell();
        } else {
            let opening = self.current.is_none() && current.is_some() && matches!(mode, Mode::Play);
            self.farewell.reset(self.clock.given, opening);
        }
        self.jump = true;
        self.changed = None;
        self.mode = mode;
        self.fade_left = frames(30, rate).max(1) as usize;
        self.track = None;
        self.joined = false;
        self.draining = false;
        self.crossfade.reset(cursor, next, self.info == info);
        self.crossfade.configure(&self.settings, self.scratch.len(), rate);
        self.current = current.map(|item| {
            let same_previous = self
                .current
                .as_ref()
                .is_some_and(|old| old.track.token == item.token && old.same_previous);
            Input::new(item, same_previous)
        });
        self.replace_next(current, next);
        self.clock.reset(cursor, rate, &self.tap);
        self.gate.reset();
        self.stretch.reset();
        self.gate.configure(&self.settings, rate);
        self.stretch.configure(&self.settings, rate);
        if self.info.sample_rate_hz != rate {
            self.ambient_tail = 0;
            self.chain = Chain::new(&self.settings, rate, 2);
            self.monitor = monitor(rate);
        } else {
            self.chain.reset();
            self.monitor.reset();
        }
        self.sounds.configure(&volume_only(&self.settings), rate);
        self.sounds.reset();
        self.chain.set_ambient(&self.ambient);
        self.info = info;
    }

    /// Once the old successor has entered a DSP delay line or the output ring we must also rewind.
    pub fn replace_next(&mut self, current: Option<&PlayItem>, next: Option<&PlayItem>) -> bool {
        let album = current.and_then(|item| item.album);
        let same = album.is_some() && album == next.and_then(|item| item.album);
        if let Some(input) = &mut self.current {
            input.track.same_album = same;
        }
        self.next = next.map(|item| Input::new(item, same));
        self.joined || self.draining || self.crossfade.uses(self.current.as_ref())
    }

    pub fn waiting_for_first_frame(&mut self) {
        self.clock.waiting = true;
    }

    pub fn promote(&mut self) {
        // Advanced can precede the last outgoing packet by several seconds.
        if !self.joined && self.crossfade.uses(self.current.as_ref()) {
            self.crossfade.tail = self.current.take();
        }
        self.current = self.next.take();
        self.joined = false;
    }

    pub fn buffered(&self, token: PlayToken) -> usize {
        self.current
            .iter()
            .chain(&self.next)
            .find(|input| input.track.token == token)
            .map_or(0, |input| {
                // A cut can consume the normal two-second queue in a single render call.
                // Read ahead through quiet packets on the control task, with a bounded reserve.
                let mut reserve = self.overlap_frames();
                if self.settings.skip_silence
                    && !input.same_previous
                    && !input.track.same_album
                    && input.data.packets.back().is_some_and(|packet| is_quiet(&packet.stereo))
                {
                    reserve = reserve.max(frames(10_000, self.info.sample_rate_hz) as usize);
                }
                input.data.frames.saturating_sub(reserve)
            })
    }

    pub fn feed(&mut self, token: PlayToken, mut batch: Batch) {
        if let Some(input) = self
            .current
            .iter_mut()
            .chain(&mut self.next)
            .find(|i| i.track.token == token)
        {
            if let Some(last) = batch.packets.back() {
                input.last = Some(last.first + (last.stereo.len() / 2) as u64);
            }
            input.data.frames += batch.frames;
            input.data.end = batch.end;
            input.data.blocked = batch.blocked;
            input.data.packets.append(&mut batch.packets);
        }
    }

    pub fn sync(&mut self, now: u64) -> (Option<Cursor>, Vec<AudioEvent>, Option<StreamInfo>) {
        self.crossfade.recycle();
        let events = self.clock.sync(now, self.info.sample_rate_hz, &self.tap);
        self.farewell.recycle(self.clock.seen);
        (self.clock.cursor, events, self.changed)
    }
}

/// Of the music only the volume counts for the short sounds.
fn volume_only(settings: &DspSettings) -> DspSettings {
    DspSettings {
        muted: settings.muted,
        volume: settings.volume,
        ..Default::default()
    }
}

fn monitor(rate: u32) -> Chain {
    let full = DspSettings {
        volume: 1.0,
        ..Default::default()
    };
    Chain::new(&full, rate, 2)
}
