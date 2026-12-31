//! Sound devices, resampling, and what reaches them.

mod consumer;
mod devices;
mod null;
mod producer;
mod resample;
mod ring;

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod cpal_format;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod cpal_sink;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
mod cpal_stream;
#[cfg(windows)]
mod windows_watch;

pub use au_contracts::audio::{OutputDevice, OutputKind};
pub use consumer::OutputStats;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub use cpal_format::choose_output_config;
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub use cpal_sink::CpalSink;
pub use devices::{DeviceChange, device_key, device_kind, diff_devices};
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub use devices::{device_key_for_id, devices, watch};
pub use null::NullSink;
pub use resample::Resampler;

use au_contracts::error::CoreError;
use au_contracts::rt::MaybeSend;
use tokio::sync::broadcast;

/// What a stream negotiated with its device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub sample_rate_hz: u32,
    pub channels: usize,
}

/// A sink asks for the next block.
pub struct Ask<'a> {
    /// Interleaved, silent, 10 ms at most.
    pub samples: &'a mut [f32],
    /// Can change between two calls, when the system moves the stream to another device.
    pub info: StreamInfo,
    /// Frames that were given before and that nobody has heard yet. So what is heard at this moment is the frame that
    /// was given `ahead` frames ago.
    pub ahead: usize,
}

/// When a block plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// After everything that waits.
    Next,
    /// At once: what waits is dropped, over a blend of 5 ms. After a seek, a pause or a skip. The sink then asks for
    /// more until enough lies ready, and `ahead` counts from this block on.
    Now,
}

/// Fills the block and says when it plays. It is called ahead of time, from a task of the runtime: never on the thread of
/// the device and never within `start`. So it may take a moment, but it never waits: without data it leaves the silence.
#[cfg(not(target_family = "wasm"))]
pub type Render = Box<dyn FnMut(Ask<'_>) -> Place + Send>;
/// As above. Nothing in a browser is `Send`.
#[cfg(target_family = "wasm")]
pub type Render = Box<dyn FnMut(Ask<'_>) -> Place>;

/// Reads the current host format only when the info panel needs it.
pub type StreamProbe = Box<dyn Fn() -> Option<au_contracts::audio::OutputStreamInfo> + Send + Sync>;

pub trait Sink: MaybeSend {
    fn stream_probe(&self) -> Option<StreamProbe> {
        None
    }

    /// The devices it can play on.
    fn devices(&self) -> Vec<OutputDevice>;

    /// Tells when one of them comes or goes, and when the system prefers another one.
    fn watch(&self) -> broadcast::Receiver<DeviceChange>;

    /// The key of the device it plays on. `None` before `start`, after `stop`, and once that device is lost.
    fn device(&self) -> Option<String>;

    /// What the next `start` opens: one of the devices by its key, or `None` for whatever the system prefers; and the
    /// rate it should run at, if it can.
    fn prefer(&mut self, device: Option<String>, sample_rate_hz: Option<u32>);

    /// Begins to ask `render`, until `stop`. When the device goes away, the sink falls silent and stays so: only the next
    /// `start` may open another one, because nobody wants headphones to continue on loudspeakers. When the user gives
    /// the system another default device, it moves there by itself. What waited moves along if the format stays.
    fn start(&mut self, render: Render) -> Result<StreamInfo, CoreError>;

    fn stop(&mut self);
}
