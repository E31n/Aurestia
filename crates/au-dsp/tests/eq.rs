//! End-to-end checks of the equaliser and its profile sources.
#![cfg(test)]

use std::f64::consts::TAU;
use std::fmt::Write as _;

use au_contracts::audio::{DspSettings, EqCurve, EqShape};
use au_contracts::error::ErrorCode;
use au_dsp::chain::{Block, Node};
use au_dsp::eq::{EqNode, HeadphoneIndex, builtin_presets, parse_autoeq, parse_autoeq_report, response};

const RATE: u32 = 48_000;

fn configure(node: &mut EqNode, eq: Option<EqCurve>) {
    node.configure(
        &DspSettings {
            eq,
            ..DspSettings::default()
        },
        RATE,
        2,
    );
}

fn process(node: &mut EqNode, samples: &mut [f32]) {
    node.process(Block {
        samples,
        channels: 2,
        sample_rate: RATE,
    });
}

#[test]
fn measured_equals_drawn() {
    let mut curve = EqCurve::flat();
    curve.preamp_db = -3.0;
    for (band, gain) in curve
        .bands
        .iter_mut()
        .zip([4.0, -2.0, 3.0, -3.0, 1.0, 5.0, -6.0, 2.0, -4.0, 3.0])
    {
        band.gain_db = gain;
    }
    curve.bands[0].shape = EqShape::LowShelf;
    curve.bands[9].shape = EqShape::HighShelf;
    let mut node = EqNode::new();
    configure(&mut node, Some(curve.clone()));

    // Integer cycles in the measurement window keep phase shifts out of the RMS ratio.
    let freqs: Vec<_> = (0..=48)
        .map(|step| (2.0 * 900_f64.powf(f64::from(step) / 48.0)).round() as f32 * 10.0)
        .collect();
    let plot = response(&curve, &freqs, RATE);
    assert_eq!(plot.len(), freqs.len());
    for (&hz, drawn) in freqs.iter().zip(plot) {
        node.reset();
        let mut samples = vec![0.0; 2 * 3 * 4800];
        for (i, frame) in samples.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            frame[0] = (TAU * f64::from(hz) * i as f64 / f64::from(RATE)).sin() as f32;
        }
        process(&mut node, &mut samples);
        let frames = samples[2 * 9600..].as_chunks::<2>().0;
        assert!(frames.iter().all(|frame| frame[1] == 0.0));
        let power: f64 = frames.iter().map(|frame| f64::from(frame[0]).powi(2)).sum();
        let measured = 10.0 * (power / 2400.0).log10();
        assert!(
            (measured - f64::from(drawn)).abs() < 0.1,
            "{hz} Hz: {measured} vs {drawn}"
        );
    }
}

#[test]
fn centre_gain_and_mono_tail_at_a_lower_rate() {
    let mut curve = EqCurve::flat();
    curve.preamp_db = -2.0;
    curve.bands[5].gain_db = 8.0;
    curve.bands[9].gain_db = 15.0; // Exactly at Nyquist, so this one is inactive.
    let gains = response(&curve, &[0.0, 1000.0, 16_000.0], 32_000);
    for (actual, expected) in gains.into_iter().zip([-2.0, 6.0, -2.0]) {
        assert!((actual - expected).abs() < 0.001);
    }

    let mut node = EqNode::new();
    let settings = DspSettings {
        eq: Some(curve),
        ..DspSettings::default()
    };
    node.configure(&settings, 32_000, 1);
    let mut samples = [0.0; 4096];
    samples[0] = 1.0;
    samples[4095] = f32::from_bits(1);
    node.process(Block {
        samples: &mut samples,
        channels: 1,
        sample_rate: 32_000,
    });
    assert!(samples[1].abs() > 0.01);
    assert!(samples.iter().all(|s| *s == 0.0 || s.is_normal()));
    assert!(samples[4000..].iter().all(|s| *s == 0.0));
}

#[test]
fn flat_is_bit_identical() {
    let mut node = EqNode::new();
    let mut disabled = EqCurve::flat();
    disabled.bands[0].on = false;
    disabled.bands[0].gain_db = 15.0;
    for curve in [None, Some(EqCurve::flat()), Some(disabled)] {
        configure(&mut node, curve);
        let input = [-0.0, 0.0, 0.123, -1.0, f32::from_bits(1), f32::from_bits(0x7fc0_1234)];
        let mut samples = input;
        process(&mut node, &mut samples);
        assert_eq!(samples.map(f32::to_bits), input.map(f32::to_bits));
    }
}

#[test]
fn dragging_a_band_never_clicks() {
    let mut node = EqNode::new();
    configure(&mut node, None);
    process(&mut node, &mut [0.25; 512]);
    let mut last = 0.25;
    for step in 0..200 {
        let mut curve = EqCurve::flat();
        let band = &mut curve.bands[9];
        band.freq_hz = if step % 2 == 0 { 20_000.0 } else { 4000.0 };
        band.q = 10.0;
        band.gain_db = if step % 3 == 0 { 15.0 } else { -15.0 };
        configure(&mut node, Some(curve));
        let mut samples = [0.25; 254];
        process(&mut node, &mut samples);
        for &[left, right] in samples.as_chunks::<2>().0 {
            assert_eq!(left, right);
            assert!((left - last).abs() < 0.005 && left.abs() < 0.3, "{last} -> {left}");
            last = left;
        }
    }

    // Sustained drive at the sharpest requested peak after the last drag.
    let mut peak = EqCurve::flat();
    peak.bands[9].freq_hz = 20_000.0;
    peak.bands[9].q = 10.0;
    peak.bands[9].gain_db = 15.0;
    configure(&mut node, Some(peak));
    let mut signal = [0.0; 8192];
    for (i, frame) in signal.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        frame[0] = (TAU * 20_000.0 * i as f64 / f64::from(RATE)).sin() as f32;
    }
    process(&mut node, &mut signal);
    assert!(signal.iter().all(|x| x.abs() < 6.0));
    assert!(signal[8000..].iter().any(|x| x.abs() > 5.6));
}

#[test]
fn ramps_for_twenty_ms_across_blocks_then_bypasses() {
    let mut node = EqNode::new();
    configure(&mut node, None);
    process(&mut node, &mut [1.0; 2]);
    let mut curve = EqCurve::flat();
    curve.preamp_db = -6.0;
    let target = 10_f32.powf(-6.0 / 20.0);
    configure(&mut node, Some(curve.clone()));
    for part in 1..=4 {
        configure(&mut node, Some(curve.clone()));
        let mut samples = [1.0; 480];
        process(&mut node, &mut samples);
        let expected = 1.0 + (target - 1.0) * part as f32 / 4.0;
        assert!((samples[479] - expected).abs() < 0.0001);
    }
    configure(&mut node, None);
    let mut samples = [1.0; 1922];
    samples[1920] = -0.0;
    process(&mut node, &mut samples);
    assert!((samples[0] - target).abs() < 0.001);
    assert_eq!(samples[1919], 1.0);
    assert_eq!(samples[1920].to_bits(), (-0.0_f32).to_bits());
}

#[test]
fn autoeq_file() {
    let text = "\u{feff}Preamp: -4.2 dB\r\n\
                Filter 1: ON LSC Fc 112 Hz Gain 3.0 dB Q 0.70\r\n\
                Filter 2: ON PK Fc 951 Hz Gain -2.5 dB Q 2.12\r\n\
                Filter 3: ON HSC Fc 8230 Hz Gain +1.3 dB Q 0.71\r\n\
                Filter 4: OFF PK Fc 123 Hz Gain 3.5 dB Q 1.2 # optional";
    let curve = parse_autoeq(text).expect("parametric text");
    assert_eq!(curve.preamp_db, -4.2);
    assert_eq!(curve.bands.len(), 10);
    assert_eq!(curve.bands[0].shape, EqShape::LowShelf);
    assert_eq!(curve.bands[1].shape, EqShape::Peak);
    assert_eq!(curve.bands[1].freq_hz, 951.0);
    assert_eq!(curve.bands[1].gain_db, -2.5);
    assert_eq!(curve.bands[1].q, 2.12);
    assert_eq!(curve.bands[2].shape, EqShape::HighShelf);
    assert!(curve.bands[3..].iter().all(|b| !b.on));
    for line in [
        "Filter 1: ON PK Fc NaN Hz Gain 0 dB Q 1",
        "Filter: ON LP Fc 80 Hz",
        "Preamp: 16 dB",
    ] {
        let error = parse_autoeq(&format!("# EQ\n{line}")).expect_err("invalid input");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert!(error.message.contains("line 2"));
    }
}

#[test]
fn more_than_ten_filters() {
    let mut text = String::from("Filter 1: OFF PK Fc 60 Hz Gain 15 dB Q 1\n");
    for i in 1..=11 {
        writeln!(text, "Filter {}: ON PK Fc {} Hz Gain -{i} dB Q 1", i + 1, 100 * i).expect("string");
    }
    let report = parse_autoeq_report(&text).expect("valid filters");
    assert_eq!(report.omitted, 2);
    assert_eq!(report.curve.bands.len(), 10);
    assert_eq!(report.curve.bands[0].freq_hz, 200.0);
    assert_eq!(report.curve.bands[9].gain_db, -11.0);
    assert_eq!(parse_autoeq(&text).expect("same selection"), report.curve);
}

#[test]
fn headphone_index_uses_the_measurement_key() {
    let row = "one\tAurora X-7\tLab A\tPreamp: -3 dB\tFilter 1: ON PK Fc 80 Hz Gain 3 dB Q 1\n";
    let data = format!("AUEQ1\n{row}two\tAurora X-7\tLab B\tPreamp: -1 dB\n");
    let index = HeadphoneIndex::open(data.as_bytes()).expect("two measurements");
    assert_eq!(index.search("aurora").len(), 2);
    let hits = index.search("lab b X7");
    assert_eq!(hits.len(), 1);
    assert_eq!(index.curve(&hits[0].key).expect("selected").preamp_db, -1.0);
    assert_eq!(index.curve("one").expect("first").bands[0].gain_db, 3.0);
    assert!(index.curve("absent").is_none());
    assert!(HeadphoneIndex::open(format!("AUEQ1\n{row}{row}").as_bytes()).is_err());
    assert!(HeadphoneIndex::open(b"AUEQ1\ninvalid").is_err());
    assert!(HeadphoneIndex::default().search("").is_empty());
}

#[test]
fn builtins_are_original_ten_band_curves() {
    let presets = builtin_presets();
    assert_eq!(presets.len(), 5);
    assert_eq!(presets[0].1, EqCurve::flat());
    for (_, curve) in &presets[1..] {
        assert_eq!(curve.bands.len(), 10);
        assert!(curve.bands.iter().any(|b| b.on && b.gain_db != 0.0));
    }
}
