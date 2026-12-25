//! Generated mono signals with known timing and pitch.
#![cfg(test)]

use std::f32::consts::TAU;

use au_analysis::beat::{BeatAnalyzer, beats};
use au_analysis::key::{KeyAnalyzer, harmonic_distance, key};
use au_contracts::model::MusicalKey;

const RATE: u32 = 8000;

fn noise(seed: &mut u32) -> f32 {
    *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
    *seed as f32 / (u32::MAX as f32 * 0.5) - 1.0
}

#[test]
fn click_tracks() {
    for (bpm, rate) in [
        (60, RATE),
        (73, 11025),
        (90, RATE),
        (112, 44100),
        (120, 48000),
        (137, RATE),
        (150, 192000),
        (169, RATE),
        (180, RATE),
        (200, RATE),
    ] {
        let mut pcm = vec![0.0; rate as usize * 9];
        let mut expected = Vec::new();
        for i in 0.. {
            let t = 0.123 + 60.0 * i as f64 / bpm as f64;
            if t >= 8.95 {
                break;
            }
            pcm[(t * rate as f64).round() as usize] = 1.0;
            expected.push((1000.0 * t).round() as u32);
        }
        let grid = beats(&pcm, rate);
        assert!((grid.bpm - bpm as f32).abs() <= 0.5, "{bpm}: {grid:?}");
        assert_eq!(grid.beats_ms.len(), expected.len(), "{bpm}: {grid:?}");
        for (&actual, target) in grid.beats_ms.iter().zip(expected) {
            assert!(actual.abs_diff(target) <= 15, "{bpm}: {actual} vs {target}");
        }
        assert!(grid.confidence > 0.5);
    }
}

#[test]
fn drifting_accents() {
    let mut pcm = vec![0.0; RATE as usize * 10];
    let mut expected = Vec::new();
    let mut time = 0.12_f32;
    for i in 0..20 {
        pcm[(time * RATE as f32).round() as usize] = if i % 4 == 2 { 1.0 } else { 0.5 };
        expected.push((time * 1000.0).round() as u32);
        time += 60.0 / (121.0 + i as f32 / 3.0);
    }
    let grid = beats(&pcm, RATE);
    assert_eq!(grid.downbeat, 2, "{grid:?}");
    assert!((grid.bpm - 124.0).abs() < 1.0, "{grid:?}");
    assert_eq!(grid.beats_ms.len(), expected.len());
    for (&actual, target) in grid.beats_ms.iter().zip(expected) {
        assert!(actual.abs_diff(target) <= 15, "{actual} vs {target}");
    }
}

fn triad(root: f32, minor: bool, t: f32) -> f32 {
    let third = if minor { 3.0 } else { 4.0 };
    [0.0, third, 7.0]
        .into_iter()
        .map(|interval| (TAU * t * root * 2.0_f32.powf(interval / 12.0)).sin())
        .sum::<f32>()
}

#[test]
fn synthetic_chords() {
    for pitch_class in 0..12 {
        for minor in [false, true] {
            let root = 220.0 * 2.0_f32.powf((pitch_class as f32 - 9.0) / 12.0);
            let pcm: Vec<_> = (0..RATE)
                .map(|i| 0.25 * triad(root, minor, i as f32 / RATE as f32))
                .collect();
            let (found, confidence) = key(&pcm, RATE);
            assert_eq!(found, MusicalKey { pitch_class, minor });
            assert!(confidence > 0.0 && confidence <= 1.0);
        }
    }
}

fn groove(bpm: f32, pitched: bool) -> Vec<f32> {
    let mut seed = 712;
    let mut pcm = vec![0.0; RATE as usize * 10];
    let period = 60.0 / bpm;
    let root = 220.0 * 2.0_f32.powf(20.0 / 1200.0);
    for (i, sample) in pcm.iter_mut().enumerate() {
        let t = i as f32 / RATE as f32;
        let beat = (t / period) as usize;
        let age = t - beat as f32 * period;
        let hiss = noise(&mut seed);
        let hat = 0.09 * hiss * (-100.0 * (age % (period * 0.5))).exp();
        let drum = if beat.is_multiple_of(2) {
            let accent = if beat.is_multiple_of(4) { 0.8 } else { 0.5 };
            accent * (TAU * age * (65.0 + 50.0 * (-40.0 * age).exp())).sin() * (-16.0 * age).exp()
        } else {
            (0.4 * hiss + 0.2 * (TAU * age * 210.0).sin()) * (-24.0 * age).exp()
        };
        *sample = drum + hat + 0.012 * hiss;
        if pitched {
            let bass = 0.14 * (TAU * age * root * 0.5).sin() * (-5.0 * age).exp();
            let chord = triad(root, true, t) * (0.07 + 0.04 * (-6.0 * age).exp());
            *sample += bass + chord;
        }
    }
    pcm
}

#[test]
fn half_and_double_time() {
    let grid = beats(&groove(170.0, false), RATE);
    assert!((grid.bpm - 170.0).abs() < 1.0, "{grid:?}");
}

#[test]
fn real_music_like() {
    for bpm in [87.0, 128.0, 174.0] {
        let pcm = groove(bpm, true);
        let grid = beats(&pcm, RATE);
        assert!((grid.bpm - bpm).abs() < 1.0, "{bpm}: {grid:?}");
        assert_eq!(
            key(&pcm, RATE).0,
            MusicalKey {
                pitch_class: 9,
                minor: true
            }
        );
    }
}

#[test]
fn no_beat_low_confidence() {
    let mut seed = 87;
    let seconds = if cfg!(debug_assertions) { 8 } else { 600 };
    let ambient: Vec<_> = (0..RATE * seconds).map(|_| noise(&mut seed) * 0.03).collect();
    assert!(beats(&ambient, RATE).confidence < 0.2);
    assert!((0.0..=1.0).contains(&key(&ambient, RATE).1));
}

#[test]
fn camelot_neighbours() {
    let a = MusicalKey {
        pitch_class: 9,
        minor: true,
    };
    let e = MusicalKey {
        pitch_class: 4,
        minor: true,
    };
    let c = MusicalKey {
        pitch_class: 0,
        minor: false,
    };
    let b_flat = MusicalKey {
        pitch_class: 10,
        minor: true,
    };
    assert_eq!(harmonic_distance(a, a), 0);
    assert_eq!(harmonic_distance(a, e), 1);
    assert_eq!(harmonic_distance(a, c), 1);
    assert_eq!(harmonic_distance(a, b_flat), 5);
    assert_eq!(
        harmonic_distance(
            a,
            MusicalKey {
                pitch_class: 6,
                minor: false
            }
        ),
        7
    );
}

#[test]
fn never_panics() {
    for pcm in [&[][..], &[0.1], &[0.0; 9000], &[f32::NAN; 9000]] {
        let grid = beats(pcm, RATE);
        assert_eq!(grid.confidence, 0.0);
        assert_eq!(key(pcm, RATE).1, 0.0);
    }
    let mut pcm = groove(128.0, true);
    for value in pcm.iter_mut().step_by(137) {
        *value = f32::NAN;
    }
    let mut rhythm = BeatAnalyzer::new(44100, pcm.len());
    let mut pitch = KeyAnalyzer::new(44100);
    for block in pcm.chunks(503) {
        rhythm.push(block);
        pitch.push(block);
    }
    for value in &mut pcm {
        if value.is_nan() {
            *value = 0.0;
        }
    }
    assert_eq!(rhythm.finish(), beats(&pcm, 44100));
    assert_eq!(pitch.finish(), key(&pcm, 44100));
}
