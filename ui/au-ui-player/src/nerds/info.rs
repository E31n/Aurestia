//! Details are read only while the listener has the audio dialog open.
use au_contracts::audio::GainMode;
use au_contracts::engine::PlayStatus;
use au_ui_kit::{Tokens, UiCx, t};
use gpui_kit::component::{WindowExt as _, v_flex};
use gpui_kit::{App, ParentElement, SharedString, Styled, Window, div, px, text};

use super::{Facts, line, rate};

fn gain_db(linear: f32) -> String {
    if linear <= 0. {
        return "−∞ dB".into();
    }
    let db = (200. * linear.log10()).round() / 10.;
    if db == 0. {
        "0.0 dB".into()
    } else {
        format!("{db:+.1} dB")
    }
}

pub(crate) fn open(ui: UiCx, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let dialog = dialog.title(t!("now_playing.audio-info")).centered().w(px(480.));
        let slice = ui.engine.slices().playback.borrow().clone();
        let Some(track) = &slice.track else {
            return dialog.child(text!(t!("now_playing.empty-title")));
        };
        let tokens = Tokens::get(cx);
        let facts = Facts::of(&slice, track, slice.position_at(ui.engine.mono_ms()));
        let mut rows: Vec<(SharedString, String)> = Vec::new();
        let dsp = &slice.dsp;
        rows.push((t!("now_playing.audio-source"), line(&facts)));
        let local_output = !slice.output.as_ref().is_some_and(|d| d.key.starts_with("cast:"));
        let levels = if local_output && slice.status == PlayStatus::Playing {
            ui.engine.tap().and_then(|tap| tap.levels())
        } else {
            None
        };
        if let Some(n) = facts.format.and_then(|f| f.channels).filter(|&n| n > 0) {
            let mut channels = n.to_string();
            if levels.is_some() {
                channels.push_str(if dsp.mono { " → 1" } else { " → 2" });
            }
            rows.push((t!("now_playing.audio-channels"), channels));
        }
        if let Some(out) = &slice.output {
            let mut device = out.name.clone();
            if let Some(hz) = out.sample_rate_hz.filter(|&hz| hz > 0) {
                device.push_str(&format!(" · {}", rate(hz)));
                if levels.is_some()
                    && facts
                        .format
                        .and_then(|f| f.sample_rate_hz)
                        .is_some_and(|source| source > 0 && source != hz)
                {
                    device.push_str(" · Rubato FFT");
                }
            }
            rows.push((t!("now_playing.audio-device"), device));
        }
        let mode = match dsp.gain_mode {
            GainMode::Auto => t!("sound.auto"),
            GainMode::Album => t!("sound.album"),
            GainMode::Track => t!("sound.track"),
            _ => t!("sound.gain-off"),
        };
        let mut gain = mode.to_string();
        if let Some((scale, limiter)) = levels {
            gain.push_str(&format!(" · {}", gain_db(scale)));
            rows.push((t!("now_playing.audio-limiter"), gain_db(limiter)));
        }
        rows.push(("ReplayGain".into(), gain));
        let mut effects = vec![format!("{:.2}×", dsp.speed)];
        if dsp.pitch_semitones != 0. {
            effects.push(t!("now_playing.audio-pitch", value = dsp.pitch_semitones.to_string()).to_string());
        }
        if dsp.eq.is_some() {
            effects.push("EQ".into());
        }
        if dsp.mono {
            effects.push(t!("now_playing.audio-mono").to_string());
        }
        if dsp.balance != 0. {
            effects.push(format!("{} {:+.0}%", t!("sound.balance"), dsp.balance * 100.));
        }
        if dsp.crossfade_ms > 0 {
            effects.push(format!("{} {} ms", t!("sound.crossfade"), dsp.crossfade_ms));
        }
        rows.push((t!("now_playing.audio-effects"), effects.join(" · ")));
        let mut body = v_flex().w_full().gap_3();
        for (index, (name, value)) in rows.into_iter().enumerate() {
            if !value.is_empty() {
                body = body.child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(tokens.ink_muted)
                                .child(text!(id = ("audio-info-name", index), name)),
                        )
                        .child(
                            div()
                                .text_color(tokens.ink)
                                .child(text!(id = ("audio-info-value", index), value)),
                        ),
                );
            }
        }
        dialog.child(body)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn meters_use_amplitude_and_hide_negative_zero() {
        assert_eq!(gain_db(0.5), "-6.0 dB");
        assert_eq!(gain_db(0.9999), "0.0 dB");
    }
}
