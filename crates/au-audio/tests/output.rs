//! What reaches the sound device, and how devices are told apart.
#![cfg(test)]

#[cfg(not(target_family = "wasm"))]
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(not(target_family = "wasm"))]
use std::sync::{Arc, Mutex};

#[cfg(not(target_family = "wasm"))]
use au_audio::output::{Ask, NullSink, Place, Render, Sink};
#[cfg(not(any(target_family = "wasm", target_os = "android")))]
use au_audio::output::{CpalSink, choose_output_config};
use au_audio::output::{DeviceChange, OutputDevice, OutputKind, Resampler, device_key, device_kind, diff_devices};
#[cfg(not(target_family = "wasm"))]
use au_contracts::error::ErrorCode;
#[cfg(not(target_family = "wasm"))]
use au_contracts::rt::Runtime;
#[cfg(not(target_family = "wasm"))]
use au_testkit::FakeRuntime;

fn make_sine(frequency: f64, sample_rate: u32, frames: usize, amplitude: f64) -> Vec<f32> {
    (0..frames)
        .map(|frame| {
            let phase = std::f64::consts::TAU * frequency * frame as f64 / f64::from(sample_rate);
            (phase.sin() * amplitude) as f32
        })
        .collect()
}

fn fit_tone(samples: &[f32], frequency: f64, sample_rate: u32) -> (f64, f64) {
    let omega = std::f64::consts::TAU * frequency / f64::from(sample_rate);
    let (mut ss, mut cc, mut sc, mut sy, mut cy) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for (index, &sample) in samples.iter().enumerate() {
        let (sin, cos) = (omega * index as f64).sin_cos();
        let value = f64::from(sample);
        ss += sin * sin;
        cc += cos * cos;
        sc += sin * cos;
        sy += sin * value;
        cy += cos * value;
    }
    let determinant = ss * cc - sc * sc;
    let a = (sy * cc - cy * sc) / determinant;
    let b = (cy * ss - sy * sc) / determinant;
    let mut residual_power = 0.0f64;
    for (index, &sample) in samples.iter().enumerate() {
        let (sin, cos) = (omega * index as f64).sin_cos();
        let model = a * sin + b * cos;
        let difference = f64::from(sample) - model;
        residual_power += difference * difference;
    }
    let count = samples.len() as f64;
    let residual_rms = (residual_power / count).sqrt();
    let signal_power = (a * a * ss + b * b * cc + 2.0 * a * b * sc) / count;
    (signal_power.sqrt(), residual_rms)
}

#[test]
fn resampler_is_clean() {
    let input_rate = 44_100;
    let output_rate = 48_000;
    let frames = 44_100;
    let input = make_sine(1_000.0, input_rate, frames, 0.5);
    let mut resampler = Resampler::new(input_rate, output_rate, 1);
    let mut output = Vec::new();
    resampler.process(&input, &mut output);

    let expected = frames * output_rate as usize / input_rate as usize;
    let latency = resampler.latency_frames();
    assert!(latency > 0);
    assert_eq!(output.len(), expected, "resampled length must be exact");

    let skip = (latency + 2_048).min(output.len() / 4);
    let end = output.len().saturating_sub(2_048);
    let (fundamental, residual) = fit_tone(&output[skip..end], 1_000.0, output_rate);
    let distortion_db = 20.0 * (residual / fundamental).log10();
    assert!(
        distortion_db < -100.0,
        "distortion {distortion_db:.2} dB must be below -100 dB"
    );
}

#[test]
fn resampler_keeps_joins() {
    let input = make_sine(1_000.0, 44_100, 44_100, 0.5);
    let mut whole = Resampler::new(44_100, 48_000, 1);
    let mut whole_output = Vec::new();
    whole.process(&input, &mut whole_output);

    let split = 22_053usize;
    let mut splitter = Resampler::new(44_100, 48_000, 1);
    let mut joined = Vec::new();
    splitter.process(&input[..split], &mut joined);
    let after_first = joined.len();
    assert!((1usize..whole_output.len()).contains(&after_first));
    splitter.process(&input[split..], &mut joined);

    assert_eq!(joined.len(), whole_output.len());
    let max_difference = whole_output
        .iter()
        .zip(joined.iter())
        .map(|(left, right)| (*left - *right).abs())
        .fold(0.0f32, f32::max);
    assert!(max_difference < 1e-6, "split processing differs by {max_difference}");

    let join = (split * 48_000) / 44_100;
    let window_start = join.saturating_sub(256);
    let window_end = (join + 256).min(joined.len());
    let max_step = joined[window_start..window_end]
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).abs())
        .fold(0.0f32, f32::max);
    let natural = (2.0 * 0.5 * (std::f64::consts::PI * 1_000.0 / 48_000.0).sin()) as f32;
    assert!(
        max_step < natural * 1.1,
        "step at the join {max_step} exceeds the natural step {natural}"
    );
}

#[test]
fn same_device_same_key() {
    let endpoint = r"\\?\swd#mmdevapi#{0.0.0.00000000}.{0edd28b2-a37e-4763-994c-2a786bd98408}";
    let first = device_key("wasapi", endpoint);
    assert_eq!(first, device_key("wasapi", endpoint), "reconnecting keeps the key");
    assert_eq!(first, device_key("WASAPI", endpoint), "a restart keeps the key");
    assert!(!first.contains("0edd28b2-a37e-4763-994c-2a786bd98408"));

    let serial_one = r"USB\VID_1234&PID_5678\000000000001";
    let serial_two = r"USB\VID_1234&PID_5678\000000000002";
    assert_ne!(
        device_key("wasapi", serial_one),
        device_key("wasapi", serial_two),
        "equal models with different serial numbers need different keys"
    );

    #[cfg(not(any(target_family = "wasm", target_os = "android")))]
    {
        let host = cpal::default_host();
        let host_id = host.id();
        let id = cpal::DeviceId::new(host_id, endpoint);
        assert_eq!(
            au_audio::output::device_key_for_id(&id),
            device_key(host_id.name(), endpoint)
        );
    }
}

#[test]
fn device_kinds() {
    assert_eq!(device_kind("Headphones (Realtek(R) Audio)"), OutputKind::Headphones);
    assert_eq!(device_kind("AirPods Pro"), OutputKind::Bluetooth);
    assert_eq!(device_kind("DELL U2720Q HDMI"), OutputKind::Hdmi);
    assert_eq!(device_kind("USB Audio Device"), OutputKind::Usb);
    assert_eq!(device_kind("Speakers (Realtek(R) Audio)"), OutputKind::Speakers);
    assert_eq!(device_kind("Mystery Audio"), OutputKind::Unknown);
}

/// The headphones are the system's default.
fn headphones_and_speakers() -> [OutputDevice; 2] {
    let device = |key: &str, kind, is_default| OutputDevice {
        key: key.to_owned(),
        name: key.to_owned(),
        kind,
        is_default,
        sample_rate_hz: Some(48_000),
    };
    [
        device("dev:headphones", OutputKind::Headphones, true),
        device("dev:speakers", OutputKind::Speakers, false),
    ]
}

#[test]
fn device_disappearance_is_reported() {
    let [headphones, speakers] = headphones_and_speakers();
    let removed = diff_devices(
        &[headphones.clone(), speakers.clone()],
        &[OutputDevice {
            is_default: true,
            ..speakers.clone()
        }],
    );
    assert!(removed.contains(&DeviceChange::Lost("dev:headphones".to_owned())));
    assert!(removed.contains(&DeviceChange::DefaultChanged("dev:speakers".to_owned())));
    assert!(removed.contains(&DeviceChange::Changed));
    let same = [speakers];
    assert!(diff_devices(&same, &same).is_empty());
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
#[test]
fn format_fallback_when_rate_is_unsupported() {
    use cpal::{SampleFormat, SupportedBufferSize, SupportedStreamConfig, SupportedStreamConfigRange};

    let default = SupportedStreamConfig::new(2, 48_000, SupportedBufferSize::Unknown, SampleFormat::F32);
    let supported = [
        SupportedStreamConfigRange::new(2, 44_100, 44_100, SupportedBufferSize::Unknown, SampleFormat::F32),
        SupportedStreamConfigRange::new(2, 48_000, 48_000, SupportedBufferSize::Unknown, SampleFormat::I16),
        SupportedStreamConfigRange::new(2, 48_000, 48_000, SupportedBufferSize::Unknown, SampleFormat::F32),
    ];

    let file_rate = choose_output_config(default, &supported, Some(44_100), Some(2));
    assert_eq!(file_rate.sample_rate(), 44_100);
    assert_eq!(file_rate.channels(), 2);
    assert_eq!(file_rate.sample_format(), SampleFormat::F32);

    let fallback = choose_output_config(default, &supported, Some(96_000), Some(2));
    assert_eq!(fallback.sample_rate(), 48_000);
    assert_eq!(fallback.sample_format(), SampleFormat::F32);
}

#[cfg(not(target_family = "wasm"))]
fn level(level: f32) -> Render {
    Box::new(move |ask: Ask<'_>| {
        ask.samples.fill(level);
        Place::Next
    })
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn null_sink_counts_underruns() {
    let rt = FakeRuntime::new();
    let mut sink = NullSink::new(rt.clone()).with_block_frames(512);
    let info = sink.start(level(0.25)).expect("null sink starts");
    assert_eq!(info.sample_rate_hz, 48_000);
    assert_eq!(info.channels, 2);

    rt.advance_ms(60);
    assert_eq!(sink.underruns(), 0);

    sink.set_stalled(true);
    rt.advance_ms(600);
    let stalled_underruns = sink.underruns();
    assert!(stalled_underruns > 0, "starved output must count underruns");
    let recorded_before_resume = sink.recorded();
    assert!(recorded_before_resume.iter().all(|sample| sample.is_finite()));
    assert!(recorded_before_resume.iter().any(|&sample| sample.abs() < 1e-6));
    assert!(
        recorded_before_resume
            .iter()
            .any(|&sample| (0.01f32..0.24f32).contains(&sample)),
        "underruns must fade rather than step"
    );

    sink.set_stalled(false);
    rt.advance_ms(30);
    let resumed_underruns = sink.underruns();
    rt.advance_ms(300);
    assert_eq!(
        sink.underruns(),
        resumed_underruns,
        "underruns must stop once the producer runs again"
    );
    assert!(sink.recorded().len() > recorded_before_resume.len());

    sink.stop();
    let recorded = sink.recorded().len();
    rt.advance_ms(100);
    assert_eq!(sink.recorded().len(), recorded, "nothing plays after the stop");
}

/// What was given minus `ahead` is what is heard, to the frame.
#[cfg(not(target_family = "wasm"))]
#[test]
fn the_sink_knows_what_is_heard() {
    let rt = FakeRuntime::new();
    let mut sink = NullSink::with_format(rt.clone(), 48_000, 1);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (log, clock) = (Arc::clone(&asked), rt.clone());
    let mut given = 0usize;
    sink.start(Box::new(move |ask: Ask<'_>| {
        assert_eq!(ask.info.sample_rate_hz, 48_000);
        log.lock().unwrap().push((clock.mono_ms(), given - ask.ahead));
        for sample in ask.samples.iter_mut() {
            *sample = given as f32;
            given += 1;
        }
        Place::Next
    }))
    .unwrap();
    assert!(asked.lock().unwrap().is_empty(), "nobody is asked within `start`");
    rt.advance_ms(1_000);

    let asked = asked.lock().unwrap();
    assert!(asked.len() > 100);
    for &(at_ms, heard) in asked.iter() {
        assert_eq!(heard as u64, at_ms * 48);
    }
    let recorded = sink.recorded();
    assert_eq!(recorded.len(), 48 * 1_010);
    assert!(
        recorded
            .iter()
            .enumerate()
            .all(|(index, sample)| *sample == index as f32)
    );
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn what_plays_now_drops_what_waits() {
    let rt = FakeRuntime::new();
    let mut sink = NullSink::with_format(rt.clone(), 48_000, 2);
    let wanted = Arc::new(AtomicU32::new(1));
    let quarters = Arc::clone(&wanted);
    let mut last = 1;
    sink.start(Box::new(move |ask: Ask<'_>| {
        let level = quarters.load(Ordering::Relaxed);
        let place = if level == last { Place::Next } else { Place::Now };
        if place == Place::Now {
            assert_eq!(ask.ahead, 48 * 190, "190 ms of the old wait");
        }
        last = level;
        ask.samples.fill(level as f32 / 4.0);
        place
    }))
    .unwrap();
    rt.advance_ms(100);
    let old = sink.recorded();
    assert!(old.iter().all(|sample| *sample == 0.25));

    wanted.store(3, Ordering::Relaxed);
    rt.advance_ms(100);
    let recorded = sink.recorded();
    let (blend, new) = recorded[old.len()..].split_at(240 * 2);
    assert!(
        blend.windows(4).all(|pair| (0.0..0.01).contains(&(pair[2] - pair[0]))),
        "the old turns into the new within 5 ms, without a step"
    );
    assert!(new.iter().all(|sample| (*sample - 0.75).abs() < 1e-6));
    assert_eq!(sink.underruns(), 0, "enough of the new lies ready");
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn a_lost_device_ends_the_sound() {
    let [headphones, speakers] = headphones_and_speakers();
    let speakers_first = [
        OutputDevice {
            is_default: false,
            ..headphones.clone()
        },
        OutputDevice {
            is_default: true,
            ..speakers.clone()
        },
    ];
    let rt = FakeRuntime::new();
    let mut sink = NullSink::new(rt.clone());
    sink.set_devices(vec![headphones.clone(), speakers.clone()]);
    let mut changes = sink.watch();
    assert_eq!(sink.device(), None);
    sink.start(level(0.25)).unwrap();
    assert_eq!(sink.device(), Some(headphones.key.clone()));

    sink.set_devices(speakers_first.to_vec());
    assert_eq!(sink.device(), Some(speakers.key.clone()), "a new default is followed");
    assert_eq!(
        changes.try_recv(),
        Ok(DeviceChange::DefaultChanged(speakers.key.clone()))
    );
    let heard = sink.recorded().len();
    rt.advance_ms(100);
    assert!(sink.recorded().len() > heard);

    sink.set_devices(vec![headphones.clone(), speakers.clone()]);
    assert_eq!(sink.device(), Some(headphones.key.clone()));
    while changes.try_recv().is_ok() {}
    sink.set_devices(speakers_first[1..].to_vec());
    assert_eq!(sink.device(), None, "the loudspeakers do not take over");
    assert_eq!(changes.try_recv(), Ok(DeviceChange::Lost(headphones.key.clone())));
    let heard = sink.recorded().len();
    rt.advance_ms(500);
    assert_eq!(sink.recorded().len(), heard);

    sink.start(level(0.25)).unwrap();
    assert_eq!(
        sink.device(),
        Some(speakers.key.clone()),
        "until somebody starts it again"
    );
    sink.prefer(Some(headphones.key.clone()), None);
    assert_eq!(sink.start(level(0.25)).unwrap_err().code, ErrorCode::DeviceUnavailable);
}

#[cfg(not(any(target_family = "wasm", target_os = "android")))]
#[test]
fn real_output_opens_when_present() {
    let rt = FakeRuntime::new();
    let mut sink = CpalSink::new(rt.clone());
    let devices = sink.devices();
    if devices.is_empty() {
        eprintln!("no output device found; skipping real-device check");
        return;
    }
    let probe = sink.stream_probe().expect("native stream monitor");
    assert!(probe().is_none());
    let info = sink.start(level(0.0)).expect("open an available output device");
    assert!(info.sample_rate_hz > 0);
    assert!(info.channels > 0);
    let playing = sink.device().expect("a playing sink names its device");
    assert!(devices.iter().any(|device| device.key == playing && device.is_default));
    let stream = probe().expect("negotiated output");
    assert_eq!(stream.sample_rate_hz, info.sample_rate_hz);
    assert_eq!(stream.channels, info.channels);
    assert_eq!(stream.device_key, playing);
    assert!(!stream.api.is_empty());
    assert!(stream.sample_bits > 0);
    rt.advance_ms(20);
    sink.stop();
    assert!(probe().is_none());
    assert_eq!(sink.device(), None);
}
