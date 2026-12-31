//! The player as the engine sees it. `au-audio` implements it for desktop and browser, Kotlin for Android.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::ids::{AlbumId, TrackId};
use crate::model::{AudioFormat, ReplayGain, Trim};
use crate::provider::StreamSource;
use crate::rt::{MaybeSend, MaybeSync};

/// New for every load. Every event carries it; events with an old one are ignored.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PlayToken(pub u64);

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayItem {
    pub token: PlayToken,
    pub track: TrackId,
    pub source: StreamSource,
    pub format: AudioFormat,
    pub gain: ReplayGain,
    pub trim: Trim,
    pub duration_ms: u32,
    /// Of the version that plays.
    pub album: Option<AlbumId>,
    /// How to blend the previous song into this one. `None`: gapless, or the crossfade from the settings.
    pub mix: Option<MixPlan>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MixPlan {
    /// Where the blend starts in the previous song.
    pub out_ms: u32,
    /// Where it starts in this one.
    pub in_ms: u32,
    pub length_ms: u32,
    pub tempo_ratio: f32,
    pub pitch_semitones: f32,
    pub bass_swap_ms: u32,
}

/// The engine's ear.
pub trait AudioEvents: MaybeSend + MaybeSync {
    /// Returns at once, keeps the order, drops nothing.
    fn on(&self, event: AudioEvent);
}

/// No method blocks or fails; failures arrive as events.
pub trait AudioBackend: MaybeSend + MaybeSync {
    /// Once, before anything else.
    fn start(&self, events: Arc<dyn AudioEvents>);
    fn load(&self, item: PlayItem, start_ms: u32, autoplay: bool);
    /// `None` clears it.
    fn preload_next(&self, item: Option<PlayItem>);
    fn play(&self);
    fn pause(&self);
    fn stop(&self);
    /// In this song and in no other: the next one may just have begun, and whoever asks does not know it yet. `seq` counts
    /// up from 1 for every load.
    fn seek(&self, token: PlayToken, ms: u32, seq: u32);
    /// The whole value, applied at once.
    fn set_dsp(&self, dsp: DspSettings);
    fn set_loop(&self, range: Option<Span>);
    fn set_ambient(&self, layers: Vec<AmbientLayer>);
    /// A short one over the music, also while it is paused. `path` is one of `Files`. What cannot be played is silence.
    fn sound(&self, path: String, volume: f32);
    /// `None` follows the system.
    fn set_output(&self, device: Option<String>);
    fn outputs(&self) -> Vec<OutputDevice>;
    /// `None` when this platform cannot hand out samples.
    fn tap(&self) -> Option<Arc<dyn PcmTap>>;
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
#[non_exhaustive]
pub enum AudioEvent {
    Loaded {
        token: PlayToken,
        format: AudioFormat,
        duration_ms: u32,
    },
    Started {
        token: PlayToken,
    },
    Paused {
        token: PlayToken,
    },
    /// Four per second.
    Position {
        token: PlayToken,
        /// The newest seek this already contains, 0 for none.
        seq: u32,
        ms: u32,
        at_mono_ms: u64,
        /// How much of the song has reached the output since `load`, in song time. Seeks, pauses and skipped silence add
        /// nothing, every turn of a loop does.
        heard_ms: u32,
    },
    /// `on`: there is no data to play.
    Waiting {
        token: PlayToken,
        on: bool,
    },
    /// A slow connection requires the complete file. None ends this wait.
    DownloadProgress {
        token: PlayToken,
        percent: Option<u8>,
    },
    /// Once a second at most, up to 16 spans.
    Buffered {
        token: PlayToken,
        spans: Vec<Span>,
    },
    /// The first frame of the preloaded song has reached the output.
    Advanced {
        from: PlayToken,
        to: PlayToken,
        /// Of `from`.
        heard_ms: u32,
    },
    Ended {
        token: PlayToken,
        heard_ms: u32,
    },
    /// With the token of the preloaded song: it will not follow, the playing one goes on.
    Failed {
        token: PlayToken,
        error: CoreError,
    },
    /// The whole stream is on disk, untouched.
    Stored {
        token: PlayToken,
        path: String,
    },
    OutputsChanged {
        devices: Vec<OutputDevice>,
    },
    /// Playback has paused. It never jumps to loudspeakers by itself.
    OutputLost {
        device: String,
    },
    /// An HTTP estimate for the timeline while the complete media is still unavailable.
    /// It must never limit decoding or become a permanent library measurement.
    DurationHint {
        token: PlayToken,
        duration_ms: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputDevice {
    /// Stays the same after reconnecting and restarting. Cast devices have `cast:<id>`.
    pub key: String,
    pub name: String,
    pub kind: OutputKind,
    pub is_default: bool,
    pub sample_rate_hz: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum OutputKind {
    Speakers,
    Headphones,
    Bluetooth,
    Usb,
    Hdmi,
    Cast,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub start_ms: u32,
    pub end_ms: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmbientLayer {
    /// `rain`, `brown-noise`, `vinyl`, `cafe`, `fire`, `wind`, `train`, `waves`.
    pub sound: String,
    pub volume: f32,
}

/// Active local output as negotiated with the host. Read on demand by Audio Info.
/// This is the client stream, not a claim about the hardware's internal format.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutputStreamInfo {
    pub device_key: String,
    pub api: &'static str,
    pub sample_rate_hz: u32,
    pub channels: usize,
    pub sample_bits: u32,
    pub floating_point: bool,
    /// Length of the latest host callback, not total playback latency.
    pub callback_frames: usize,
}

/// The newest samples in mono, for visualisers.
pub trait PcmTap: MaybeSend + MaybeSync {
    /// Never waits.
    fn latest(&self, out: &mut [f32]) -> TapInfo;

    /// Local device details if available. No stream query runs on the audio thread.
    fn output_stream(&self) -> Option<OutputStreamInfo> {
        None
    }

    /// Linear ReplayGain and limiter multipliers at the end of the latest rendered music block.
    /// Backends without metering omit the reading.
    fn levels(&self) -> Option<(f32, f32)> {
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TapInfo {
    pub sample_rate_hz: u32,
    /// How many samples of `out` were filled.
    pub written: u32,
    pub playing: bool,
}

/// Everything that changes the sound.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DspSettings {
    /// 0 to 1, where the slider stands. The amplitude is its third power.
    pub volume: f32,
    pub muted: bool,
    pub gain_mode: GainMode,
    /// -15 to 15.
    pub preamp_db: f32,
    pub eq: Option<EqCurve>,
    /// 0 to 12 000; 0 is gapless.
    pub crossfade_ms: u32,
    /// 0.5 to 2, the pitch stays.
    pub speed: f32,
    /// -12 to 12.
    pub pitch_semitones: f32,
    /// -1 is left, 1 is right.
    pub balance: f32,
    pub mono: bool,
    pub skip_silence: bool,
    pub crossfade_on_skip: bool,
    pub fade_on_pause: bool,
    /// Additional adjustment for songs without the selected ReplayGain tag, -15 to 15 dB.
    pub untagged_db: f32,
}

impl Default for DspSettings {
    fn default() -> Self {
        Self {
            volume: 0.8,
            muted: false,
            gain_mode: GainMode::Auto,
            preamp_db: 0.0,
            eq: None,
            crossfade_ms: 0,
            speed: 1.0,
            pitch_semitones: 0.0,
            balance: 0.0,
            mono: false,
            skip_silence: false,
            crossfade_on_skip: false,
            fade_on_pause: true,
            untagged_db: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum GainMode {
    Off,
    Track,
    Album,
    /// `Album` next to a song of the same album, else `Track`.
    #[default]
    Auto,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqCurve {
    pub preamp_db: f32,
    /// Exactly 10.
    pub bands: Vec<EqBand>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EqBand {
    pub shape: EqShape,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
    pub on: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[non_exhaustive]
pub enum EqShape {
    #[default]
    Peak,
    LowShelf,
    HighShelf,
}

impl EqCurve {
    pub const CENTRES_HZ: [f32; 10] = [
        31.5, 63.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16_000.0,
    ];

    /// Ten peaks that change nothing yet.
    pub fn flat() -> Self {
        let band = |freq_hz| EqBand {
            shape: EqShape::Peak,
            freq_hz,
            gain_db: 0.0,
            q: 1.41,
            on: true,
        };
        Self {
            preamp_db: 0.0,
            bands: Self::CENTRES_HZ.map(band).to_vec(),
        }
    }
}
