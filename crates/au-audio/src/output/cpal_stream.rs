//! Opening cpal output streams and writing samples into them.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use au_contracts::error::{CoreError, ErrorCode};
use cpal::traits::{DeviceTrait, HostTrait};
use cpal::{SampleFormat, SizedSample, StreamConfig, SupportedStreamConfigRange};

use super::StreamInfo;
use super::consumer::{AtomicStats, DeviceConsumer, SinkSample};
use super::cpal_format::choose_output_config;
use super::devices::device_key_for_id;
use super::ring::Ring;

pub(crate) const FAULT_ROUTE: u8 = 1;
pub(crate) const FAULT_LOST: u8 = 2;
pub(crate) const FAULT_CHANGED: u8 = 4;

pub(crate) struct OpenedStream {
    pub(crate) stream: cpal::Stream,
    pub(crate) ring: Arc<Ring>,
    pub(crate) info: StreamInfo,
    pub(crate) key: String,
    pub(crate) api: &'static str,
    pub(crate) format: SampleFormat,
    pub(crate) callback_frames: Arc<AtomicUsize>,
}

pub(crate) fn open_output_stream(
    selected_key: Option<&str>,
    preferred_rate: Option<u32>,
    stats: &Arc<AtomicStats>,
    fault: &Arc<AtomicU8>,
) -> Result<OpenedStream, CoreError> {
    let host = cpal::default_host();
    let device = resolve_output_device(&host, selected_key)?;
    let id = device.id().map_err(map_cpal_error)?;
    let key = device_key_for_id(&id);
    let default_config = device.default_output_config().map_err(map_cpal_error)?;
    let supported: Vec<SupportedStreamConfigRange> = match device.supported_output_configs() {
        Ok(configs) => configs.collect(),
        Err(_) => Vec::new(),
    };
    let config = choose_output_config(default_config, &supported, preferred_rate, None);
    let sample_format = config.sample_format();
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    if rate == 0 || channels == 0 {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "output device returned an empty format",
        ));
    }
    let info = StreamInfo {
        sample_rate_hz: rate,
        channels,
    };
    let context = StreamContext {
        ring: Arc::new(Ring::new(rate, channels)),
        stats: Arc::clone(stats),
        fault: Arc::clone(fault),
        rate,
        channels,
        callback_frames: Arc::new(AtomicUsize::new(0)),
    };
    let stream = build_output_stream(&device, config.config(), sample_format, &context)?;
    Ok(OpenedStream {
        stream,
        ring: context.ring,
        info,
        key,
        api: host.id().name(),
        format: sample_format,
        callback_frames: context.callback_frames,
    })
}

fn resolve_output_device(host: &cpal::Host, selected_key: Option<&str>) -> Result<cpal::Device, CoreError> {
    if let Some(key) = selected_key {
        let outputs = host.output_devices().map_err(map_cpal_error)?;
        for device in outputs {
            if let Ok(id) = device.id()
                && device_key_for_id(&id) == key
            {
                return Ok(device);
            }
        }
        return Err(CoreError::new(
            ErrorCode::DeviceUnavailable,
            "output device is no longer available",
        ));
    }
    host.default_output_device()
        .ok_or_else(|| CoreError::new(ErrorCode::DeviceUnavailable, "no default output device"))
}

struct StreamContext {
    ring: Arc<Ring>,
    stats: Arc<AtomicStats>,
    fault: Arc<AtomicU8>,
    rate: u32,
    channels: usize,
    callback_frames: Arc<AtomicUsize>,
}

fn build_output_stream(
    device: &cpal::Device,
    config: StreamConfig,
    format: SampleFormat,
    context: &StreamContext,
) -> Result<cpal::Stream, CoreError> {
    match format {
        SampleFormat::F32 => build_stream::<f32>(device, config, context),
        SampleFormat::F64 => build_stream::<f64>(device, config, context),
        SampleFormat::I8 => build_stream::<i8>(device, config, context),
        SampleFormat::I16 => build_stream::<i16>(device, config, context),
        SampleFormat::I24 => build_stream::<cpal::I24>(device, config, context),
        SampleFormat::I32 => build_stream::<i32>(device, config, context),
        SampleFormat::I64 => build_stream::<i64>(device, config, context),
        SampleFormat::U8 => build_stream::<u8>(device, config, context),
        SampleFormat::U16 => build_stream::<u16>(device, config, context),
        SampleFormat::U24 => build_stream::<cpal::U24>(device, config, context),
        SampleFormat::U32 => build_stream::<u32>(device, config, context),
        SampleFormat::U64 => build_stream::<u64>(device, config, context),
        _ => Err(CoreError::new(
            ErrorCode::Unsupported,
            "output sample format is not supported",
        )),
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    context: &StreamContext,
) -> Result<cpal::Stream, CoreError>
where
    T: SizedSample + SinkSample,
{
    let mut consumer = DeviceConsumer::new(context.rate, context.channels, Arc::clone(&context.stats));
    let ring = Arc::clone(&context.ring);
    let fault = Arc::clone(&context.fault);
    let stats = Arc::clone(&context.stats);
    let (rate, channels) = (context.rate, context.channels);
    let frames = context.callback_frames.clone();
    device
        .build_output_stream::<T, _, _>(
            config,
            move |data: &mut [T], info: &cpal::OutputCallbackInfo| {
                // The first of these frames is heard after the latency, the last one a buffer later. Half a buffer is
                // right on average, whenever between two calls somebody asks.
                let time = info.timestamp();
                let latency =
                    time.playback.duration_since(time.callback).as_micros() as u64 * u64::from(rate) / 1_000_000;
                frames.store(data.len() / channels, Ordering::Relaxed);
                stats.set_delay_frames(latency as usize + data.len() / channels / 2);
                consumer.fill(&ring, data);
            },
            move |error| {
                let bits = fault_bits(error.kind());
                if bits != 0 {
                    fault.fetch_or(bits, Ordering::Release);
                }
            },
            None,
        )
        .map_err(map_cpal_error)
}

fn fault_bits(kind: cpal::ErrorKind) -> u8 {
    match kind {
        cpal::ErrorKind::StreamInvalidated => FAULT_ROUTE,
        cpal::ErrorKind::DeviceNotAvailable => FAULT_LOST,
        cpal::ErrorKind::DeviceChanged => FAULT_CHANGED,
        _ => 0,
    }
}

pub(crate) fn map_cpal_error(error: cpal::Error) -> CoreError {
    let code = match error.kind() {
        cpal::ErrorKind::DeviceNotAvailable | cpal::ErrorKind::DeviceBusy | cpal::ErrorKind::HostUnavailable => {
            ErrorCode::DeviceUnavailable
        }
        cpal::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
        cpal::ErrorKind::UnsupportedConfig | cpal::ErrorKind::UnsupportedOperation => ErrorCode::Unsupported,
        cpal::ErrorKind::InvalidInput => ErrorCode::InvalidInput,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, "could not use the output device")
}

macro_rules! impl_sink_sample {
    ($($ty:ty),* $(,)?) => {
        $(
            impl SinkSample for $ty {
                fn from_f32(value: f32) -> Self {
                    <Self as cpal::FromSample<f32>>::from_sample_(value)
                }
            }
        )*
    };
}

impl_sink_sample!(f64, i8, i16, i32, i64, u8, u16, u32, u64, cpal::I24, cpal::U24);
