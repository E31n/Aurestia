//! Stats for nerds: what plays and how it reaches the ears, as one quiet line.

use au_contracts::engine::PlaybackSlice;
use au_contracts::model::{AudioFormat, Availability, Codec, Track};
use au_ui_kit::Registry;
use au_ui_kit::t;

mod info;
pub(crate) use info::open;

pub fn register(_: &mut Registry) {}

/// What the line is made from. Something unknown is `None` and is left out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub format: Option<AudioFormat>,
    pub output_rate_hz: Option<u32>,
    /// `Some(true)`: a file on this computer; `Some(false)`: a stream from a server.
    pub local: Option<bool>,
    pub transcoded: bool,
    pub buffer_ms: Option<u32>,
}

impl Facts {
    /// Reads the facts of the song that plays at `position_ms`.
    pub fn of(slice: &PlaybackSlice, track: &Track, position_ms: u32) -> Self {
        let version = slice
            .version
            .and_then(|id| track.versions.iter().find(|version| version.id == id));
        let format = slice.format.or(version.map(|version| version.format));
        let local = version.and_then(|version| match version.availability {
            Availability::Local | Availability::Downloaded => Some(true),
            Availability::Online => Some(false),
            _ => None,
        });
        let buffer_ms = slice
            .buffered
            .iter()
            .filter(|span| (span.start_ms..span.end_ms).contains(&position_ms))
            .map(|span| span.end_ms - position_ms)
            .max();
        Self {
            format,
            output_rate_hz: slice.output.as_ref().and_then(|device| device.sample_rate_hz),
            local,
            transcoded: slice.transcoded,
            buffer_ms,
        }
    }
}

/// `FLAC / 24 bit / 96 kHz / 2 914 kbps / Local`, with only what is known: nothing is shown as 0.
pub fn line(facts: &Facts) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(format) = facts.format {
        parts.push(codec_name(format.codec).to_owned());
        if let Some(bits) = format.bit_depth.filter(|bits| *bits > 0) {
            parts.push(t!("now_playing.nerds-bit", value = bits.to_string()).to_string());
        }
        if let Some(hz) = format.sample_rate_hz.filter(|hz| *hz > 0) {
            parts.push(rate(hz));
        }
        if let Some(kbps) = format.bitrate_kbps.filter(|kbps| *kbps > 0) {
            parts.push(t!("now_playing.nerds-bitrate", value = grouped(kbps)).to_string());
        }
    }
    match facts.local {
        Some(true) => parts.push(t!("now_playing.nerds-local").to_string()),
        Some(false) => parts.push(t!("now_playing.nerds-stream").to_string()),
        None => {}
    }
    if facts.transcoded {
        parts.push(t!("now_playing.nerds-transcoded").to_string());
    }
    let source_rate = facts
        .format
        .and_then(|format| format.sample_rate_hz)
        .filter(|hz| *hz > 0);
    if let Some(output) = facts.output_rate_hz.filter(|hz| *hz > 0) {
        match source_rate {
            Some(source) if source == output => {}
            Some(_) => parts.push(t!("now_playing.nerds-resampled", rate = rate(output)).to_string()),
            None => parts.push(t!("now_playing.nerds-output", rate = rate(output)).to_string()),
        }
    }
    if let Some(ms) = facts.buffer_ms.filter(|ms| *ms > 0) {
        parts.push(t!("now_playing.nerds-buffer", seconds = seconds(ms)).to_string());
    }
    parts.join(" / ")
}

fn codec_name(codec: Codec) -> &'static str {
    match codec {
        Codec::Flac => "FLAC",
        Codec::Alac => "ALAC",
        Codec::Wav => "WAV",
        Codec::Aiff => "AIFF",
        Codec::Mp3 => "MP3",
        Codec::Aac => "AAC",
        Codec::HeAac => "HE-AAC",
        Codec::Opus => "Opus",
        Codec::Vorbis => "Vorbis",
        _ => "Other",
    }
}

fn rate(hz: u32) -> String {
    if hz < 1000 {
        return t!("now_playing.nerds-hertz", value = hz.to_string()).to_string();
    }
    let whole = hz / 1000;
    let rest = hz % 1000;
    let value = if rest == 0 {
        whole.to_string()
    } else {
        let decimals = format!("{rest:03}");
        format!("{whole}.{}", decimals.trim_end_matches('0'))
    };
    t!("now_playing.nerds-kilohertz", value = value).to_string()
}

/// Groups thousands with a thin space: `2 914`.
fn grouped(number: u32) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('\u{2009}');
        }
        out.push(digit);
    }
    out
}

fn seconds(ms: u32) -> String {
    let tenths = (u64::from(ms) + 50) / 100;
    let whole = tenths / 10;
    let part = tenths % 10;
    if part == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{part}")
    }
}
