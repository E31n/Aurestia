//! Choosing a supported stream format for a device.

use cpal::{SampleFormat, SupportedStreamConfig, SupportedStreamConfigRange};

/// Picks a supported configuration. A requested rate wins when the device supports it; otherwise the
/// device's own rate is kept so the caller can resample.
pub fn choose_output_config(
    default: SupportedStreamConfig,
    supported: &[SupportedStreamConfigRange],
    requested_rate: Option<u32>,
    requested_channels: Option<usize>,
) -> SupportedStreamConfig {
    if requested_rate.is_none() && requested_channels.is_none() {
        return default;
    }

    if let Some(rate) = requested_rate {
        let mut best: Option<(i32, SupportedStreamConfig)> = None;
        for range in supported {
            let Some(config) = range.try_with_sample_rate(rate) else {
                continue;
            };
            if !is_supported_format(config.sample_format()) {
                continue;
            }
            let score = config_score(config, requested_rate, requested_channels, default);
            if best.as_ref().is_none_or(|(top, _)| score > *top) {
                best = Some((score, config));
            }
        }
        if default.sample_rate() == rate && is_supported_format(default.sample_format()) {
            let score = config_score(default, requested_rate, requested_channels, default);
            if best.as_ref().is_none_or(|(top, _)| score > *top) {
                best = Some((score, default));
            }
        }
        if let Some((_, config)) = best {
            return config;
        }
    }

    let mut best: Option<(i32, SupportedStreamConfig)> = None;
    if is_supported_format(default.sample_format()) {
        best = Some((
            config_score(default, requested_rate, requested_channels, default),
            default,
        ));
    }
    for range in supported {
        let candidate = range
            .try_with_standard_sample_rate()
            .or_else(|| range.try_with_sample_rate(range.max_sample_rate()));
        let Some(config) = candidate else {
            continue;
        };
        if !is_supported_format(config.sample_format()) {
            continue;
        }
        let score = config_score(config, requested_rate, requested_channels, default);
        if best.as_ref().is_none_or(|(top, _)| score > *top) {
            best = Some((score, config));
        }
    }
    match best {
        Some((_, config)) => config,
        None => default,
    }
}

fn is_supported_format(format: SampleFormat) -> bool {
    matches!(
        format,
        SampleFormat::F32
            | SampleFormat::F64
            | SampleFormat::I8
            | SampleFormat::I16
            | SampleFormat::I24
            | SampleFormat::I32
            | SampleFormat::I64
            | SampleFormat::U8
            | SampleFormat::U16
            | SampleFormat::U24
            | SampleFormat::U32
            | SampleFormat::U64
    )
}

fn config_score(
    config: SupportedStreamConfig,
    requested_rate: Option<u32>,
    requested_channels: Option<usize>,
    default: SupportedStreamConfig,
) -> i32 {
    let format = config.sample_format();
    let format_score = if format == SampleFormat::F32 {
        100
    } else if format == default.sample_format() {
        80
    } else if format == SampleFormat::F64 {
        70
    } else if matches!(
        format,
        SampleFormat::I16 | SampleFormat::U16 | SampleFormat::I32 | SampleFormat::U32
    ) {
        50
    } else {
        10
    };
    let channels = config.channels() as usize;
    let default_channels = default.channels() as usize;
    let channel_score = if requested_channels == Some(channels) {
        100
    } else if channels == 2 {
        60
    } else if channels == 1 {
        40
    } else if channels == default_channels {
        20
    } else {
        0
    };
    let rate_score = if requested_rate == Some(config.sample_rate()) {
        50
    } else if config.sample_rate() == 48_000 {
        3
    } else if config.sample_rate() == 44_100 {
        2
    } else {
        0
    };
    format_score + channel_score + rate_score
}
