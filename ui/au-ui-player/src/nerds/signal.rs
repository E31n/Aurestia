//! Format, settings and meters have different lifetimes. Rebuild them together for each playback update.
use au_contracts::audio::{DspSettings, EqCurve, GainMode, OutputKind};
use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::model::{ReplayGain, Track};
use au_dsp::ambient::SOUNDS;
use au_ui_kit::{IconName, UiCx, t};
use gpui_kit::SharedString;

use super::{Facts, codec_name, details, is_cast, rate, seconds, source};

pub(super) struct Stage {
    pub icon: IconName,
    pub name: SharedString,
    pub value: SharedString,
    pub rows: Vec<(Option<SharedString>, SharedString)>,
}

impl Stage {
    fn new(icon: IconName, name: SharedString, value: SharedString) -> Self {
        Self {
            icon,
            name,
            value,
            rows: Vec::new(),
        }
    }

    fn row(&mut self, name: SharedString, value: SharedString) {
        self.rows.push((Some(name), value));
    }

    fn note(&mut self, value: impl Into<SharedString>) {
        self.rows.push((None, value.into()));
    }
}

pub(super) struct Signal {
    pub stages: Vec<Stage>,
    pub changes: Vec<String>,
    pub metered: bool,
    pub source_rate: Option<u32>,
    pub device_rate: Option<u32>,
    pub block_ms: Option<f64>,
    pub gain: Option<f32>,
    pub cast: bool,
}

impl Signal {
    pub fn read(ui: &UiCx, slice: &PlaybackSlice, track: &Track) -> Self {
        let facts = Facts::of(slice, track, slice.position_at(ui.engine.mono_ms()));
        // Local virtual endpoints can also be named AirPlay or Chromecast.
        // A matching host stream is stronger evidence than a name heuristic.
        let local = ui.engine.tap();
        let stream = local.as_ref().and_then(|tap| tap.output_stream()).filter(|s| {
            slice
                .output
                .as_ref()
                .is_some_and(|out| !out.key.starts_with("cast:") && out.key == s.device_key)
        });
        let cast = stream.is_none() && slice.output.as_ref().is_some_and(is_cast);
        let tap = if slice.status == PlayStatus::Playing && !cast {
            local
        } else {
            None
        };
        let live = tap.as_ref().map(|tap| tap.latest(&mut [])).filter(|info| info.playing);
        let render_rate = live.map(|info| info.sample_rate_hz).filter(|hz| *hz > 0);
        let levels = live
            .and(tap)
            .and_then(|tap| tap.levels())
            .filter(|(gain, limiter)| gain.is_finite() && *gain >= 0. && limiter.is_finite() && *limiter >= 0.);
        let mut path = Self {
            stages: vec![decoder(&facts, slice.format.is_some())],
            changes: Vec::new(),
            metered: levels.is_some(),
            gain: levels.map(|(gain, _)| gain),
            source_rate: facts.format.and_then(|fmt| fmt.sample_rate_hz).filter(|hz| *hz > 0),
            device_rate: stream
                .as_ref()
                .map(|s| s.sample_rate_hz)
                .filter(|hz| *hz > 0)
                .or(render_rate),
            block_ms: stream
                .as_ref()
                .filter(|s| s.sample_rate_hz > 0 && s.callback_frames > 0)
                .map(|s| s.callback_frames as f64 * 1000. / f64::from(s.sample_rate_hz)),
            cast,
        };
        if !cast {
            // The source is converted to the renderer's clock before the stereo DSP chain.
            if let (Some(from), Some(to)) = (
                slice.format.and_then(|f| f.sample_rate_hz).filter(|hz| *hz > 0),
                render_rate,
            ) {
                let mut stage = Stage::new(IconName::Soundwave, t!("audio_info.resampler"), rate(to).into());
                if from == to {
                    stage.note(t!("audio_info.unchanged"));
                } else {
                    stage.value = t!("audio_info.conversion", from = rate(from), to = rate(to));
                    if levels.is_some() {
                        stage.note(t!("audio_info.fft"));
                    }
                    path.changes.push(t!("audio_info.resampler").to_string());
                }
                path.stages.push(stage);
            }
            let tags = track
                .versions
                .iter()
                .find(|v| Some(v.id) == slice.version && !slice.transcoded)
                .map(|v| v.gain);
            path.processing(slice, tags, levels, render_rate);
            path.volume(&slice.dsp);
        }
        path.stages.push(output(slice, cast, stream.as_ref()));
        path
    }

    fn loudness(&mut self, stage: &mut Stage, dsp: &DspSettings, tags: Option<ReplayGain>, gain: Option<f32>) {
        let mode = match dsp.gain_mode {
            GainMode::Auto => t!("sound.auto"),
            GainMode::Album => t!("sound.album"),
            GainMode::Track => t!("sound.track"),
            GainMode::Off => t!("sound.off"),
            _ => t!("audio_info.unknown"),
        };
        stage.row(t!("audio_info.leveling"), mode);
        if dsp.gain_mode != GainMode::Off {
            if let Some(db) = tags.and_then(|g| g.track_db).filter(|db| db.is_finite()) {
                stage.row(t!("audio_info.track-tag"), decibels(db));
            }
            if let Some(db) = tags.and_then(|g| g.album_db).filter(|db| db.is_finite()) {
                stage.row(t!("audio_info.album-tag"), decibels(db));
            }
            stage.row(t!("audio_info.preamp"), decibels(dsp.preamp_db));
            if dsp.untagged_db != 0. {
                stage.row(t!("sound.untagged"), decibels(dsp.untagged_db));
            }
        }
        if let Some(gain) = gain {
            stage.row(t!("audio_info.replaygain"), gain_db(gain));
            if gain != 1. {
                self.changes.push(t!("audio_info.replaygain").to_string());
            }
        }
    }

    fn equalizer(&mut self, stage: &mut Stage, eq: Option<&EqCurve>, render_rate: Option<u32>) {
        if let Some(eq) = eq {
            // A flat profile and enabled bands above Nyquist leave the signal alone.
            let bands = eq
                .bands
                .iter()
                .filter(|b| b.on && b.gain_db != 0. && render_rate.is_none_or(|hz| b.freq_hz * 2. < hz as f32))
                .count();
            let value = if bands > 0 {
                t!("audio_info.bands", count = bands as u32)
            } else if eq.preamp_db == 0. {
                t!("sound.flat")
            } else {
                t!("audio_info.on")
            };
            stage.row(t!("audio_info.eq"), value);
            stage.row(t!("audio_info.eq-preamp"), decibels(eq.preamp_db));
            if bands > 0 || eq.preamp_db != 0. {
                self.changes.push(t!("audio_info.eq").to_string());
            }
        } else {
            stage.row(t!("audio_info.eq"), t!("sound.off"));
        }
    }

    fn processing(
        &mut self,
        slice: &PlaybackSlice,
        tags: Option<ReplayGain>,
        levels: Option<(f32, f32)>,
        render_rate: Option<u32>,
    ) {
        let dsp = &slice.dsp;
        let mut stage = if self.metered {
            Stage::new(IconName::Tuning3, t!("audio_info.processing"), t!("audio_info.pcm"))
        } else {
            Stage::new(
                IconName::Tuning3,
                t!("audio_info.processing"),
                t!("now_playing.audio-effects"),
            )
        };
        self.loudness(&mut stage, dsp, tags, levels.map(|(gain, _)| gain));
        self.equalizer(&mut stage, dsp.eq.as_ref(), render_rate);
        let layers: Vec<_> = SOUNDS
            .into_iter()
            .filter(|&name| {
                slice
                    .ambient
                    .iter()
                    .rfind(|l| l.sound == name)
                    .is_some_and(|l| l.volume > 0.)
            })
            .map(|name| t!(&format!("ambient.{name}")).to_string())
            .collect();
        if !layers.is_empty() {
            stage.row(t!("audio_info.ambient"), layers.join(" · ").into());
            self.changes.push(t!("audio_info.ambient").to_string());
        }
        if self.metered || dsp.mono {
            stage.row(
                t!("audio_info.mix"),
                if dsp.mono {
                    t!("audio_info.mono-mix")
                } else {
                    t!("audio_info.stereo")
                },
            );
            if dsp.mono || (self.metered && slice.format.and_then(|f| f.channels).is_some_and(|n| n > 0 && n != 2)) {
                self.changes.push(t!("audio_info.mix").to_string());
            }
        }
        let balance = if dsp.balance == 0. {
            t!("sound.center")
        } else {
            self.changes.push(t!("sound.balance").to_string());
            let value = format!("{:.0}", dsp.balance.abs() * 100.);
            if dsp.balance < 0. {
                t!("sound.left", value = value)
            } else {
                t!("sound.right", value = value)
            }
        };
        stage.row(t!("sound.balance"), balance);
        stage.row(
            t!("sound.speed"),
            t!("sound.times", value = format!("{:.2}", dsp.speed)),
        );
        if dsp.speed != 1. {
            self.changes.push(t!("sound.speed").to_string());
        }
        if dsp.pitch_semitones != 0. {
            stage.row(
                t!("sound.pitch"),
                t!("now_playing.audio-pitch", value = dsp.pitch_semitones.to_string()),
            );
            self.changes.push(t!("sound.pitch").to_string());
        }
        if dsp.crossfade_ms > 0 {
            stage.row(
                t!("sound.crossfade"),
                t!("sound.seconds", value = (dsp.crossfade_ms as f64 / 1000.).to_string()),
            );
        }
        if dsp.skip_silence {
            stage.row(t!("sound.skip-silence"), t!("audio_info.on"));
        }
        if let Some((_, limiter)) = levels {
            let value = if limiter == 1. {
                t!("audio_info.idle")
            } else {
                self.changes.push(t!("audio_info.limiter").to_string());
                gain_db(limiter)
            };
            stage.row(t!("now_playing.audio-limiter"), value);
        }
        self.stages.push(stage);
    }

    fn volume(&mut self, dsp: &DspSettings) {
        let percent = t!("audio_info.percent", value = format!("{:.0}", dsp.volume * 100.));
        let mut stage = if dsp.muted {
            let mut stage = Stage::new(IconName::VolumeCross, t!("audio_info.volume"), t!("audio_info.muted"));
            stage.row(t!("audio_info.slider"), percent);
            stage
        } else {
            Stage::new(IconName::VolumeLoud, t!("audio_info.volume"), percent)
        };
        // The slider is cubic. The ramp's instantaneous amplitude isn't published.
        let target = if dsp.muted { 0. } else { dsp.volume.powi(3) };
        stage.row(t!("audio_info.target"), gain_db(target));
        if target != 1. {
            self.changes.push(t!("audio_info.volume").to_string());
        }
        self.stages.push(stage);
    }
}

fn decoder(facts: &Facts, playback_format: bool) -> Stage {
    let name = if playback_format {
        t!("audio_info.decoder")
    } else {
        t!("now_playing.audio-source")
    };
    let codec = facts
        .format
        .map_or_else(|| t!("audio_info.unknown"), |format| codec_name(format.codec).into());
    let mut stage = Stage::new(IconName::MusicNote, name, codec);
    if let Some(format) = facts.format {
        let mut parts = details(format);
        if let Some(n) = format.channels.filter(|n| *n > 0) {
            let channels = match n {
                1 => t!("now_playing.audio-mono"),
                2 => t!("audio_info.stereo"),
                _ => t!("audio_info.channels", count = u32::from(n)),
            };
            parts.push(channels.to_string());
        }
        if !parts.is_empty() {
            stage.note(parts.join(" · "));
        }
    }
    let source = source(facts);
    if !source.is_empty() {
        stage.row(t!("audio_info.source"), source.join(" · ").into());
    }
    if let Some(ms) = facts.buffer_ms {
        stage.row(t!("audio_info.buffer"), t!("sound.seconds", value = seconds(ms)));
    }
    stage
}

fn output(slice: &PlaybackSlice, cast: bool, stream: Option<&au_contracts::audio::OutputStreamInfo>) -> Stage {
    let Some(out) = &slice.output else {
        return Stage::new(IconName::Speaker, t!("audio_info.output"), t!("audio_info.unknown"));
    };
    let kind = match out.kind {
        _ if cast => t!("audio_info.cast"),
        OutputKind::Speakers => t!("audio_info.speakers"),
        OutputKind::Headphones => t!("audio_info.headphones"),
        OutputKind::Bluetooth => t!("audio_info.bluetooth"),
        OutputKind::Usb => t!("audio_info.usb"),
        OutputKind::Hdmi => t!("audio_info.hdmi"),
        _ if out.is_default => t!("sound.default"),
        _ if out.name.trim().is_empty() => t!("audio_info.unknown"),
        _ => SharedString::default(),
    };
    let mut stage = Stage::new(
        if cast { IconName::Screencast } else { IconName::Speaker },
        t!("audio_info.output"),
        kind,
    );
    if !out.name.trim().is_empty() && (out.name != stage.value || stream.is_some()) {
        stage.note(out.name.clone());
    }
    if let Some(stream) = stream.filter(|s| !cast && s.device_key == out.key && s.sample_rate_hz > 0) {
        stage.value = stream.api.into();
        let format = if stream.floating_point {
            t!("audio_info.float", bits = stream.sample_bits.to_string())
        } else {
            t!("audio_info.integer", bits = stream.sample_bits.to_string())
        };
        let channels = match stream.channels {
            1 => t!("now_playing.audio-mono"),
            2 => t!("audio_info.stereo"),
            n => t!("audio_info.channels", count = n as u32),
        };
        stage.row(
            t!("audio_info.stream-format"),
            format!("{format} · {} · {channels}", rate(stream.sample_rate_hz)).into(),
        );
        if stream.callback_frames != 0 {
            let ms = stream.callback_frames as f64 * 1000.0 / f64::from(stream.sample_rate_hz);
            stage.row(
                t!("audio_info.callback"),
                t!(
                    "audio_info.frames",
                    frames = stream.callback_frames.to_string(),
                    ms = format!("{ms:.1}")
                ),
            );
        }
        stage.row(
            t!("audio_info.dither"),
            if stream.floating_point {
                t!("audio_info.unneeded")
            } else {
                t!("sound.off")
            },
        );
    } else if let Some(hz) = out.sample_rate_hz.filter(|hz| *hz > 0) {
        stage.row(t!("audio_info.device-rate"), rate(hz).into());
    }
    if cast {
        stage.note(t!("audio_info.remote"));
    }
    stage
}

fn decibels(db: f32) -> SharedString {
    let rounded = (db * 10.).round() / 10.;
    if rounded == 0. {
        t!("sound.zero")
    } else {
        t!("sound.db", value = format!("{rounded:+.1}"))
    }
}

pub(super) fn gain_db(linear: f32) -> SharedString {
    if linear <= 0. {
        return t!("sound.db", value = "−∞");
    }
    decibels(20. * linear.log10())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn negotiated_format_is_only_shown_for_the_matching_local_device() {
        let output_device = au_contracts::audio::OutputDevice {
            key: "test".into(),
            name: "Test".into(),
            kind: OutputKind::Speakers,
            is_default: true,
            sample_rate_hz: Some(44100),
        };
        let slice = PlaybackSlice {
            output: Some(output_device),
            ..PlaybackSlice::default()
        };
        let mut stream = au_contracts::audio::OutputStreamInfo {
            device_key: "test".into(),
            api: "WASAPI",
            sample_rate_hz: 48000,
            channels: 2,
            sample_bits: 32,
            floating_point: true,
            callback_frames: 480,
        };
        let stage = output(&slice, false, Some(&stream));
        assert_eq!(stage.value, "WASAPI");
        assert!(
            stage
                .rows
                .iter()
                .any(|(_, v)| v.contains("32-bit float") && v.contains("48 kHz"))
        );
        assert!(
            stage
                .rows
                .iter()
                .any(|(_, v)| v.contains("480 frames") && v.contains("10.0 ms"))
        );
        assert_ne!(output(&slice, true, Some(&stream)).value, "WASAPI");
        stream.device_key = "unplugged".into();
        assert_ne!(output(&slice, false, Some(&stream)).value, "WASAPI");
    }

    #[test]
    fn meters_use_amplitude_and_hide_negative_zero() {
        assert_eq!(gain_db(0.5), "-6.0 dB");
        assert_eq!(gain_db(0.9999), "0 dB");
        assert_eq!(gain_db(0.), "−∞ dB");
    }
}
