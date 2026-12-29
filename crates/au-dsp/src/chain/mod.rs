//! The in-place processing chain: replay gain, crossfade, EQ, ambient mix, balance and mono, volume and limiter.
//! Length-changing stages such as `SilenceGate` and `Stretcher` run before it, since this chain cannot change a block's
//! frame count.

pub(crate) mod ramp;

use au_contracts::audio::{AmbientLayer, DspSettings};
use au_contracts::model::ReplayGain;

use crate::ambient::AmbientMixer;
use crate::balance::BalanceStage;
use crate::eq::EqNode;
use crate::gain::{GainStage, VolumeStage};
use crate::limiter::Limiter;
use crate::xfade::{Curve, XfadeMixer};

pub struct Block<'a> {
    pub samples: &'a mut [f32],
    pub channels: usize,
    pub sample_rate: u32,
}

pub trait Node: Send {
    fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize);
    fn process(&mut self, block: Block<'_>);
    fn reset(&mut self);
}

pub trait LengthNode: Send {
    fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize);
    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved;
    fn finish(&mut self, output: &mut [f32]) -> usize;
    fn delay_frames(&self) -> usize;
    fn reset(&mut self);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub used: usize,
    pub made: usize,
}

pub struct Chain {
    sample_rate: u32,
    channels: usize,
    ramp_frames: u32,
    started: bool,
    gain: GainStage,
    incoming: GainStage,
    eq: EqNode,
    xfade: XfadeMixer,
    ambient: AmbientMixer,
    balance: BalanceStage,
    volume: VolumeStage,
    limiter: Limiter,
}

impl Chain {
    pub fn new(dsp: &DspSettings, sample_rate: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let ramp_frames = ramp_frames(sample_rate);
        let mut eq = EqNode::new();
        eq.configure(dsp, sample_rate, channels);
        let mut ambient = AmbientMixer::new();
        ambient.configure(dsp, sample_rate, channels);
        Self {
            sample_rate,
            channels,
            ramp_frames,
            started: false,
            gain: GainStage::new(dsp, ramp_frames),
            eq,
            incoming: GainStage::new(dsp, ramp_frames),
            xfade: XfadeMixer::new(),
            ambient,
            balance: BalanceStage::new(dsp),
            volume: VolumeStage::new(dsp),
            limiter: Limiter::new(sample_rate),
        }
    }

    pub fn update(&mut self, dsp: &DspSettings) {
        let snap = !self.started;
        self.gain.update(dsp, snap, self.ramp_frames);
        self.balance.update(dsp, snap, self.ramp_frames);
        self.volume.update(dsp, snap, self.ramp_frames);
        self.eq.configure(dsp, self.sample_rate, self.channels);
        self.incoming.update(dsp, snap, self.ramp_frames);
        self.ambient.configure(dsp, self.sample_rate, self.channels);
    }

    pub fn set_track(&mut self, gain: ReplayGain, same_album: bool) {
        let snap = !self.started;
        self.gain.set_track(gain, same_album, snap);
    }

    pub fn set_ambient(&mut self, layers: &[AmbientLayer]) {
        self.ambient.set_layers(layers);
    }

    pub fn process(&mut self, block: Block<'_>) {
        self.process_with(block, |_| {});
    }

    /// `over` adds something on top of the finished music, like a short sound. It follows the volume and the limiter of
    /// the app, and nothing else.
    pub fn process_with(&mut self, block: Block<'_>, over: impl FnOnce(Block<'_>)) {
        self.process_pair(block, &mut [], over);
    }

    /// Both gain stages run until the last mixed frame. Keep the incoming ramp at the join.
    pub fn begin_crossfade(&mut self, gain: ReplayGain, length: usize, offset: usize) {
        self.incoming.set_track(gain, false, true);
        self.xfade.start(length, Curve::EqualPower);
        self.xfade.seek(offset);
    }

    pub fn process_pair(&mut self, block: Block<'_>, incoming: &mut [f32], over: impl FnOnce(Block<'_>)) {
        let Block {
            samples,
            channels,
            sample_rate,
        } = block;
        if channels == 0 || samples.is_empty() {
            return;
        }
        self.gain.process(&mut *samples, channels);
        if self.xfade.remaining() > 0 && !incoming.is_empty() {
            self.incoming.process(incoming, channels);
            self.xfade.mix(samples, incoming, channels);
            if self.xfade.remaining() == 0 {
                std::mem::swap(&mut self.gain, &mut self.incoming);
            }
        }
        self.eq.process(Block {
            samples: &mut *samples,
            channels,
            sample_rate,
        });
        self.ambient.process(Block {
            samples: &mut *samples,
            channels,
            sample_rate,
        });
        self.balance.process(&mut *samples, channels);
        over(Block {
            samples: &mut *samples,
            channels,
            sample_rate,
        });
        self.volume.process(&mut *samples, channels);
        self.limiter.process(&mut *samples, channels);
        self.started = true;
    }

    /// Linear gain applied by the primary track and the shared output limiter.
    pub fn levels(&self) -> (f32, f32) {
        (self.gain.current(), self.limiter.current())
    }

    pub fn reset(&mut self) {
        self.started = false;
        self.gain.reset();
        self.incoming.reset();
        self.eq.reset();
        self.xfade.reset();
        self.ambient.reset();
        self.balance.reset();
        self.volume.reset();
        self.limiter.reset();
    }
}

fn ramp_frames(sample_rate: u32) -> u32 {
    ((u64::from(sample_rate) * 20).div_ceil(1000) as u32).max(1)
}
