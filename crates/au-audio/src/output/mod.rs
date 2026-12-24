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
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
pub use devices::device_key_for_id;
pub use devices::{DeviceChange, device_key, device_kind, devices, diff_devices, watch};
pub use null::NullSink;
pub use resample::Resampler;

use au_contracts::error::CoreError;

/// What a stream negotiated with its device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    pub sample_rate_hz: u32,
    pub channels: usize,
}

/// Fills a block with interleaved samples. It is called ahead of time, not on the thread of the device.
pub type Render = Box<dyn FnMut(&mut [f32], StreamInfo) + Send>;

pub trait Sink: Send {
    fn start(&mut self, render: Render) -> Result<StreamInfo, CoreError>;
    fn stop(&mut self);
}
