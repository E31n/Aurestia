//! Streaming through uneven buffers, including the last partial analysis window.
#![cfg(test)]

use au_contracts::audio::DspSettings;
use au_dsp::chain::LengthNode;
use au_dsp::stretch::Stretcher;

const RATE: usize = 48_000;

fn settings(speed: f32, pitch_semitones: f32) -> DspSettings {
    DspSettings {
        speed,
        pitch_semitones,
        ..Default::default()
    }
}

fn tone(frames: usize) -> Vec<f32> {
    (0..frames)
        .map(|i| (0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / RATE as f64).sin()) as f32)
        .collect()
}

fn feed(node: &mut Stretcher, mut input: &[f32], out: &mut Vec<f32>) {
    let mut block = [0.0; 509];
    while !input.is_empty() {
        let moved = node.process(&input[..input.len().min(997)], &mut block);
        assert!(moved.used > 0 || moved.made > 0);
        input = &input[moved.used..];
        out.extend_from_slice(&block[..moved.made]);
    }
}

fn drain(node: &mut Stretcher, out: &mut Vec<f32>) {
    let mut block = [0.0; 137];
    loop {
        let made = node.finish(&mut block);
        if made == 0 {
            break;
        }
        out.extend_from_slice(&block[..made]);
    }
    assert_eq!(node.delay_frames(), 0);
    assert_eq!(node.finish(&mut block), 0);
}

fn check_pitch(speed: f32, semitones: f32) {
    let mut node = Stretcher::new();
    node.configure(&settings(speed, semitones), RATE as u32, 1);
    let input = tone(RATE * 3);
    let mut output = Vec::new();
    feed(&mut node, &input, &mut output);
    drain(&mut node, &mut output);
    assert!(output.iter().all(|x| x.is_finite()));
    let duration = (input.len() as f64 / f64::from(speed)).round() as usize;
    // PreservePitch can quantise the duration when the native hops cannot meet both targets.
    assert!(output.len().abs_diff(duration) < duration / 100);
    let steady = &output[RATE / 4..output.len() - RATE / 4];
    let mut crossings = steady
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[0] <= 0.0 && pair[1] > 0.0)
        .map(|(i, pair)| i as f64 - f64::from(pair[0] / (pair[1] - pair[0])));
    let start = crossings.next().expect("audible tone");
    let (cycles, end) = crossings.enumerate().last().expect("multiple periods");
    let hz = (cycles + 1) as f64 * RATE as f64 / (end - start);
    let cents = 1200.0 * (hz / 440.0).log2() - 100.0 * f64::from(semitones);
    assert!(
        cents.abs() <= 3.0,
        "{speed}x {semitones} st: {hz} Hz, {cents} cents off"
    );
}

#[test]
fn pitch_is_kept() {
    for speed in [0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0] {
        check_pitch(speed, 0.0);
    }
}

#[test]
fn semitones_are_exact() {
    for step in -12..=12 {
        check_pitch(1.0, step as f32);
    }
    // The extreme combination preserves pitch while the clock follows the achieved tempo.
    check_pitch(1.9, -12.0);
}

#[test]
fn one_and_zero_are_bit_identical() {
    let mut node = Stretcher::new();
    node.configure(&settings(1.0, 0.0), RATE as u32, 2);
    let input = [-0.0_f32, f32::from_bits(1), 0.25, -0.75, 0.0, 1.0];
    let mut output = [0.0_f32; 4];
    let moved = node.process(&input, &mut output);
    assert_eq!((moved.used, moved.made), (2, 2));
    assert_eq!(output.map(f32::to_bits), input.map(f32::to_bits)[..4]);
    assert_eq!(node.delay_frames(), 0);
    assert_eq!(node.finish(&mut output), 0);
}

#[test]
fn the_last_note_is_heard() {
    let mut node = Stretcher::new();
    node.configure(&settings(0.75, 0.0), RATE as u32, 1);
    let mut input = vec![0.0; RATE];
    input.extend(tone(1_200));
    let mut output = Vec::new();
    feed(&mut node, &input, &mut output);
    let before = output.len();
    assert!(node.delay_frames() > 0);
    drain(&mut node, &mut output);
    assert_eq!(output.len(), 65_600);
    assert!(output[before.max(64_000)..].iter().any(|x| x.abs() > 0.15));
    node.reset();
    let mut again = Vec::new();
    feed(&mut node, &input, &mut again);
    drain(&mut node, &mut again);
    assert_eq!(again, output);
}

#[test]
fn changing_speed_does_not_click() {
    let mut node = Stretcher::new();
    let input = tone(4 * RATE + 37);
    let mut out = Vec::new();
    for (chunk, speed) in input[37..].chunks(RATE).zip([1.0, 0.75, 1.5, 1.0]) {
        node.configure(&settings(speed, 0.0), RATE as u32, 1);
        feed(&mut node, chunk, &mut out);
    }
    drain(&mut node, &mut out);
    assert!(out.len().abs_diff(RATE * 4) < RATE / 20);
    let step = out.windows(2).map(|w| (w[0] - w[1]).abs()).fold(0.0_f32, f32::max);
    let natural = (std::f32::consts::PI * 440.0 / RATE as f32).sin();
    assert!(step < 2.0 * natural, "largest step {step}, natural step {natural}");
    assert_eq!(&out[out.len() - 4096..], &input[input.len() - 4096..]);
}
