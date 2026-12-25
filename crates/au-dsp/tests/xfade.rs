//! Crossfade envelopes on interleaved PCM.
#![cfg(test)]

use au_dsp::xfade::{Curve, XfadeMixer};

#[test]
fn level_stays_even() {
    let mut seed = 0x4032_1234_u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / 8_388_608.0 - 1.0
    };
    let mut mixer = XfadeMixer::new();
    mixer.start(96_000, Curve::EqualPower);
    for _ in 0..24 {
        let mut a = [0.0; 4_000].map(|_| noise());
        let b = [0.0; 4_000].map(|_| noise());
        mixer.mix(&mut a, &b, 1);
        let power = a.iter().map(|x| x * x).sum::<f32>() / a.len() as f32;
        // Uniform noise in [-1, 1] has mean square 1/3.
        let db = 10.0 * (3.0 * power).log10();
        assert!(db.abs() < 1.0, "level changed by {db} dB");
    }
}

#[test]
fn linear_stereo_across_blocks() {
    let mut mixer = XfadeMixer::new();
    mixer.start(5, Curve::Linear);
    let mut a = [1.0, 0.0].repeat(5);
    let b = [0.0, 1.0].repeat(5);
    mixer.mix(&mut a[..4], &b[..4], 2);
    mixer.mix(&mut a[4..], &b[4..], 2);
    assert_eq!(a, [1.0, 0.0, 0.75, 0.25, 0.5, 0.5, 0.25, 0.75, 0.0, 1.0]);
}

#[test]
fn disabled_is_bit_exact() {
    let mut mixer = XfadeMixer::new();
    mixer.start(0, Curve::EqualPower);
    let mut a = [-0.0, 0.625, -0.25];
    let before = a.map(f32::to_bits);
    mixer.mix(&mut a, &[1.0; 3], 1);
    assert_eq!(a.map(f32::to_bits), before);
}
