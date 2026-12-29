//! Volume and ReplayGain.

use au_contracts::audio::{DspSettings, GainMode};
use au_contracts::model::ReplayGain;

use crate::chain::ramp::Ramp;
use crate::limiter::CEILING;

pub(crate) struct GainStage {
    ramp: Ramp,
    ramp_frames: u32,
    mode: GainMode,
    preamp_db: f32,
    untagged_db: f32,
    tags: ReplayGain,
    same_album: bool,
}

impl GainStage {
    pub(crate) fn new(dsp: &DspSettings, ramp_frames: u32) -> Self {
        let mode = dsp.gain_mode;
        let preamp_db = dsp.preamp_db;
        let tags = ReplayGain::default();
        let same_album = false;
        let target = target_gain(mode, preamp_db, dsp.untagged_db, tags, same_album);
        Self {
            ramp: Ramp::new(target),
            ramp_frames,
            mode,
            preamp_db,
            untagged_db: dsp.untagged_db,
            tags,
            same_album,
        }
    }

    pub(crate) fn update(&mut self, dsp: &DspSettings, snap: bool, ramp_frames: u32) {
        self.mode = dsp.gain_mode;
        self.preamp_db = dsp.preamp_db;
        self.untagged_db = dsp.untagged_db;
        self.ramp_frames = ramp_frames;
        self.refresh(snap);
    }

    pub(crate) fn set_track(&mut self, tags: ReplayGain, same_album: bool, snap: bool) {
        self.tags = tags;
        self.same_album = same_album;
        self.refresh(snap);
    }

    pub(crate) fn current(&self) -> f32 {
        self.ramp.current()
    }

    fn refresh(&mut self, snap: bool) {
        let target = target_gain(self.mode, self.preamp_db, self.untagged_db, self.tags, self.same_album);
        self.ramp.set_target(target, self.ramp_frames, snap);
    }

    pub(crate) fn reset(&mut self) {
        self.ramp.snap_to_target();
    }

    pub(crate) fn process(&mut self, samples: &mut [f32], channels: usize) {
        if samples.is_empty() || channels == 0 {
            return;
        }
        if self.ramp.is_settled() {
            let gain = self.ramp.current();
            if gain == 1.0 {
                return;
            }
            if gain == 0.0 {
                samples.fill(0.0);
                return;
            }
            for sample in samples {
                *sample *= gain;
            }
            return;
        }
        for frame in samples.chunks_mut(channels) {
            let gain = self.ramp.advance();
            for sample in frame {
                *sample *= gain;
            }
        }
    }
}

pub(crate) struct VolumeStage {
    ramp: Ramp,
}

impl VolumeStage {
    pub(crate) fn new(dsp: &DspSettings) -> Self {
        Self {
            ramp: Ramp::new(volume_target(dsp)),
        }
    }

    pub(crate) fn update(&mut self, dsp: &DspSettings, snap: bool, ramp_frames: u32) {
        self.ramp.set_target(volume_target(dsp), ramp_frames, snap);
    }

    pub(crate) fn reset(&mut self) {
        self.ramp.snap_to_target();
    }

    pub(crate) fn process(&mut self, samples: &mut [f32], channels: usize) {
        if samples.is_empty() || channels == 0 {
            return;
        }
        if self.ramp.is_settled() {
            let gain = self.ramp.current();
            if gain == 1.0 {
                return;
            }
            if gain == 0.0 {
                samples.fill(0.0);
                return;
            }
            for sample in samples {
                *sample *= gain;
            }
            return;
        }
        for frame in samples.chunks_mut(channels) {
            let gain = self.ramp.advance();
            for sample in frame {
                *sample *= gain;
            }
        }
    }
}

fn target_gain(mode: GainMode, preamp_db: f32, untagged_db: f32, tags: ReplayGain, same_album: bool) -> f32 {
    let (db, peak) = match mode {
        GainMode::Off => return 1.0,
        GainMode::Track => (tags.track_db, tags.track_peak),
        GainMode::Album => (tags.album_db, tags.album_peak),
        GainMode::Auto => {
            if same_album {
                (tags.album_db, tags.album_peak)
            } else {
                (tags.track_db, tags.track_peak)
            }
        }
        _ => (None, None),
    };
    let db = match db {
        Some(value) if value.is_finite() => value,
        _ if untagged_db.is_finite() => untagged_db.clamp(-15.0, 15.0),
        _ => 0.0,
    };
    let preamp = if preamp_db.is_finite() { preamp_db } else { 0.0 };
    let total_db = (db + preamp).clamp(-120.0, 120.0);
    let mut linear = if total_db == 0.0 {
        1.0
    } else {
        10.0_f32.powf(total_db / 20.0)
    };
    if let Some(peak) = peak.filter(|peak| peak.is_finite() && *peak > 0.0) {
        let allowed = CEILING / peak;
        if allowed < linear {
            linear = allowed;
        }
    }
    linear.max(0.0)
}

fn volume_target(dsp: &DspSettings) -> f32 {
    if dsp.muted {
        return 0.0;
    }
    let volume = if dsp.volume.is_finite() {
        dsp.volume.clamp(0.0, 1.0)
    } else {
        0.0
    };
    volume * volume * volume
}
