//! Stream in uneven blocks so decisions cannot depend on the caller's packet size.
#![cfg(test)]

use au_contracts::audio::DspSettings;
use au_dsp::chain::{LengthNode, Moved};
use au_dsp::silence::{SilenceGate, find_silence};

const RATE: usize = 48_000;

fn gate(channels: usize) -> SilenceGate {
    let mut node = SilenceGate::new();
    node.configure(
        &DspSettings {
            skip_silence: true,
            ..Default::default()
        },
        RATE as u32,
        channels,
    );
    node
}

fn feed(node: &mut SilenceGate, mut input: &[f32], channels: usize, out: &mut Vec<f32>) -> usize {
    let mut skipped = 0;
    let mut block = [0.0; 137];
    while !input.is_empty() {
        let before = node.delay_frames();
        let moved = node.process(&input[..input.len().min(997 * channels)], &mut block);
        assert_ne!(moved, Moved::default());
        let released = before + moved.used - node.delay_frames();
        if moved.made == 0 {
            skipped += released;
        } else {
            assert_eq!(released, moved.made, "a pass cannot include a skip");
        }
        input = &input[moved.used * channels..];
        out.extend_from_slice(&block[..moved.made * channels]);
    }
    skipped
}

fn drain(node: &mut SilenceGate, channels: usize, out: &mut Vec<f32>) {
    let mut block = [0.0; 113];
    loop {
        let before = node.delay_frames();
        let made = node.finish(&mut block);
        assert_eq!(before, made + node.delay_frames());
        if made == 0 {
            break;
        }
        out.extend_from_slice(&block[..made * channels]);
    }
    assert_eq!(node.delay_frames(), 0);
    assert_eq!(node.finish(&mut block), 0);
}

#[test]
fn long_silence_shrinks() {
    let mut node = gate(1);
    for (frames, kept) in [
        (10 * RATE, RATE / 2),
        (400 * 48, 400 * 48),
        (1_500 * 48, 1_500 * 48),
        (1_500 * 48 + 1, RATE / 2),
    ] {
        node.reset();
        let mut output = Vec::new();
        let skipped = feed(&mut node, &vec![0.0; frames], 1, &mut output);
        drain(&mut node, 1, &mut output);
        assert_eq!(skipped, frames - kept);
        assert_eq!(output, vec![0.0; kept]);
    }
}

#[test]
fn quiet_music_is_not_silence() {
    let mut node = gate(2);
    let mut input = Vec::new();
    for i in 0..4 * RATE {
        let fade = 10.0_f32.powf(-2.5) * (1.0 - i as f32 / (4 * RATE) as f32);
        let phase = std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32;
        input.extend([0.0, phase.sin() * fade]);
    }
    input.extend([0.001, -0.001].repeat(2 * RATE));
    let mut output = Vec::new();
    assert_eq!(feed(&mut node, &input, 2, &mut output), 0);
    drain(&mut node, 2, &mut output);
    assert_eq!(output, input);
}

#[test]
fn one_call_passes_or_skips() {
    let mut node = gate(1);
    let mut input = vec![0.25; 451];
    input.extend(vec![0.0005; 2 * RATE]);
    input.extend(vec![-0.0005; RATE]);
    input.extend([-0.25; 763]);
    let mut output = Vec::new();
    assert_eq!(feed(&mut node, &input, 1, &mut output), 5 * RATE / 2);
    drain(&mut node, 1, &mut output);
    let cut = 451 + RATE / 4;
    let fade = 20 * 48;
    assert_eq!(&output[..cut - fade], &input[..cut - fade]);
    assert_eq!(&output[cut + fade..], &input[cut + fade + 5 * RATE / 2..]);
    assert_eq!(&output[cut - 1..=cut], &[0.0, 0.0]);
    assert!(output[cut - fade..cut].windows(2).all(|w| w[0] > w[1]));
    assert!(output[cut..cut + fade].windows(2).all(|w| w[0] > w[1]));
}

#[test]
fn short_pause_at_the_end_is_kept() {
    let mut node = gate(1);
    let input = vec![-0.0003; 400 * 48];
    let mut output = Vec::new();
    assert_eq!(feed(&mut node, &input, 1, &mut output), 0);
    assert!(node.delay_frames() > 0);
    drain(&mut node, 1, &mut output);
    assert_eq!(output, input);
}

#[test]
fn switching_off_preserves_buffered_frames() {
    let mut node = gate(1);
    let mut output = Vec::new();
    let pause = vec![0.0003; RATE];
    feed(&mut node, &pause, 1, &mut output);
    node.configure(&DspSettings::default(), RATE as u32, 1);
    let next = [-0.0, 0.25, -0.125];
    feed(&mut node, &next, 1, &mut output);
    assert_eq!(output[..RATE], pause);
    assert_eq!(output[RATE..], next);
    assert_eq!(node.delay_frames(), 0);
}

#[test]
fn off_by_default_passes_bits_without_delay() {
    let mut node = SilenceGate::new();
    node.configure(&DspSettings::default(), RATE as u32, 2);
    let input = [-0.0, f32::from_bits(1), 0.25, -0.75].repeat(RATE);
    let mut output = vec![0.0; input.len()];
    let frames = input.len() / 2;
    assert_eq!(
        node.process(&input, &mut output),
        Moved {
            used: frames,
            made: frames
        }
    );
    assert!(input.iter().zip(&output).all(|(a, b)| a.to_bits() == b.to_bits()));
    assert_eq!(node.delay_frames(), 0);
    assert_eq!(node.finish(&mut output[..]), 0);
}

#[test]
fn finds_only_the_quiet_edges() {
    let mut samples = vec![0.0009; 73 * 48];
    samples.push(-0.001);
    samples.extend(vec![0.0; RATE * 2]);
    samples.push(0.1);
    samples.extend(vec![-0.0001; 181 * 48]);
    assert_eq!(find_silence(&samples, RATE as u32), (73, 181));
    assert_eq!(find_silence(&[], RATE as u32), (0, 0));
}
