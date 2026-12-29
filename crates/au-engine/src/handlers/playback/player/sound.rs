//! What shapes the sound, and where it comes out.

use au_contracts::audio::{AmbientLayer, DspSettings, OutputDevice};
use au_contracts::engine::{PlaybackIntent, SettingKey};
use au_contracts::error::{CoreError, ErrorCode};

use super::Player;
use crate::handlers::playback::message::Effect;

#[derive(Default)]
pub struct Sound {
    pub dsp: DspSettings,
    pub ambient: Vec<AmbientLayer>,
    pub outputs: Vec<OutputDevice>,
    /// `None`: whatever the system uses.
    chosen: Option<String>,
    /// Moving to zero clears the slider. Never restore a different output's level.
    before_zero: Option<(Option<String>, f32)>,
}

impl Sound {
    /// Where the music comes out, as far as anybody knows.
    pub fn output(&self) -> Option<&OutputDevice> {
        let chosen = self
            .chosen
            .as_ref()
            .and_then(|key| self.outputs.iter().find(|device| device.key == *key));
        chosen.or_else(|| self.outputs.iter().find(|device| device.is_default))
    }
}

impl Player {
    pub(super) fn apply_profile(&mut self) {
        let mut dsp = self.sound.dsp.clone();
        self.profiles.apply(self.sound.output(), &mut dsp);
        self.set_dsp(dsp);
    }

    /// All intents that are neither about the song nor about its place.
    pub(super) fn change_sound(&mut self, intent: PlaybackIntent) {
        let mut dsp = self.sound.dsp.clone();
        match intent {
            PlaybackIntent::SetVolume { value } => {
                let value = value.clamp(0.0, 1.0);
                if value == 0.0 && dsp.volume > 0.0 {
                    self.sound.before_zero = Some((self.sound.output().map(|d| d.key.clone()), dsp.volume));
                }
                // Send the chosen level and unmute together so the old level never sounds first.
                dsp.volume = value;
                dsp.muted = false;
            }
            PlaybackIntent::SetMuted { on } => {
                if !on && dsp.volume == 0.0 {
                    let output = self.sound.output().map(|d| d.key.as_str());
                    dsp.volume = self
                        .sound
                        .before_zero
                        .as_ref()
                        .filter(|(key, _)| key.as_deref() == output)
                        .map_or(0.1, |(_, volume)| *volume);
                }
                dsp.muted = on;
            }
            PlaybackIntent::SetSpeed { value } => dsp.speed = value.clamp(0.5, 2.0),
            PlaybackIntent::SetPitch { semitones } => dsp.pitch_semitones = semitones.clamp(-12.0, 12.0),
            PlaybackIntent::SetEq { .. } if self.sound.output().is_some_and(crate::handlers::sound::cast) => return,
            PlaybackIntent::SetEq { curve } => dsp.eq = curve,
            PlaybackIntent::SetGainMode { mode } => dsp.gain_mode = mode,
            PlaybackIntent::SetUntaggedGain { db } => dsp.untagged_db = db.clamp(-15.0, 15.0),
            PlaybackIntent::SetCrossfade { ms } => dsp.crossfade_ms = ms.min(12_000),
            PlaybackIntent::SetBalance { value } => dsp.balance = value.clamp(-1.0, 1.0),
            PlaybackIntent::SetMono { on } => dsp.mono = on,
            PlaybackIntent::SetSkipSilence { on } => dsp.skip_silence = on,
            PlaybackIntent::SetFadeOnPause { on } => dsp.fade_on_pause = on,
            PlaybackIntent::SetCrossfadeOnSkip { on } => dsp.crossfade_on_skip = on,
            PlaybackIntent::SetAmbient { layers } => return self.set_ambient(layers),
            PlaybackIntent::SelectOutput { device } => {
                self.sound.chosen.clone_from(&device);
                self.apply_profile();
                return self.out.push(Effect::Output(device));
            }
            _ => return self.not_here_yet(),
        }
        let before = self.sound.dsp.clone();
        self.set_dsp(dsp);
        if before != self.sound.dsp {
            self.profiles.edited(&before, &self.sound.dsp);
        }
    }

    /// The shown time does not jump with a new speed: it is counted anew from this moment on.
    pub(super) fn set_dsp(&mut self, dsp: DspSettings) {
        if dsp == self.sound.dsp {
            return;
        }
        // The setting has the same rules, and names what is wrong. A number that is none does not even get there.
        let value = serde_json::to_value(&dsp).unwrap_or_default();
        if let Err(problem) = SettingKey::PlaybackDsp.check(&value) {
            let error = CoreError::new(ErrorCode::InvalidInput, problem);
            return self.out.push(Effect::Report(error));
        }
        if dsp.speed != self.sound.dsp.speed {
            self.clock.set_speed(dsp.speed, self.around.mono_ms);
        }
        self.sound.dsp = dsp.clone();
        self.out.push(Effect::Dsp(dsp));
    }

    fn set_ambient(&mut self, mut layers: Vec<AmbientLayer>) {
        if layers.iter().any(|layer| layer.volume.is_nan()) {
            let error = CoreError::new(ErrorCode::InvalidInput, "a volume that is no number");
            return self.out.push(Effect::Report(error));
        }
        for layer in &mut layers {
            layer.volume = layer.volume.clamp(0.0, 1.0);
        }
        self.sound.ambient.clone_from(&layers);
        self.out.push(Effect::Ambient(layers));
    }
}
