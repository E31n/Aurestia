//! Deterministic checks on the generated sounds, including joins between unrelated block sizes.
#![cfg(test)]

use au_contracts::audio::{AmbientLayer, DspSettings, EqCurve, GainMode};
use au_contracts::model::ReplayGain;
use au_dsp::ambient::AmbientMixer;
use au_dsp::chain::{Block, Chain, Node};

const RATE: u32 = 8_000;
const SOUNDS: [&str; 8] = ["rain", "brown-noise", "vinyl", "cafe", "fire", "wind", "train", "waves"];

fn layer(sound: &str, volume: f32) -> AmbientLayer {
    AmbientLayer {
        sound: sound.into(),
        volume,
    }
}

fn mixer(rate: u32, channels: usize, layers: &[AmbientLayer]) -> AmbientMixer {
    let mut node = AmbientMixer::new();
    node.configure(&DspSettings::default(), rate, channels);
    node.set_layers(layers);
    node
}

fn render(node: &mut AmbientMixer, frames: usize) -> Vec<f32> {
    let mut samples = vec![0.0; frames * 2];
    node.process(Block {
        samples: &mut samples,
        channels: 2,
        sample_rate: RATE,
    });
    samples
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|x| x * x).sum::<f32>() / samples.len() as f32).sqrt()
}

fn check_envelope(name: &str, envelope: &mut [f32]) {
    let mean = envelope.iter().sum::<f32>() / envelope.len() as f32;
    for level in envelope.iter_mut() {
        *level -= mean;
    }
    let energy = envelope.iter().map(|x| x * x).sum::<f32>();
    for lag in 20..=600 {
        let mut dot = 0.0;
        for i in lag..envelope.len() {
            dot += envelope[i] * envelope[i - lag];
        }
        assert!(dot.abs() / energy < 0.20, "{name} repeats at {} ms", lag * 100);
    }
}

#[test]
fn loops_are_seamless() {
    for name in SOUNDS {
        let mut node = mixer(RATE, 2, &[layer(name, 1.0)]);
        let mut block = [0.0_f32; 1_600]; // 100 ms
        let mut previous = [0.0_f32; 2];
        let mut dc = [0.0_f64; 2];
        let mut envelope = Vec::with_capacity(6_000);
        let mut largest = 0.0_f32;
        let step_limit = match name {
            "brown-noise" => 0.05,
            "train" | "wind" => 0.18,
            "vinyl" | "fire" => 0.55,
            _ => 0.37,
        };
        for _ in 0..6_000 {
            block.fill(0.0);
            node.process(Block {
                samples: &mut block,
                channels: 2,
                sample_rate: RATE,
            });
            let mut energy = 0.0;
            for &[l, r] in block.as_chunks::<2>().0 {
                largest = largest.max((l - previous[0]).abs()).max((r - previous[1]).abs());
                previous = [l, r];
                dc[0] += f64::from(l);
                dc[1] += f64::from(r);
                energy += l * l + r * r;
            }
            let level = (energy / block.len() as f32).sqrt();
            assert!(level > 0.003 && level < 0.1, "{name} RMS {level}");
            envelope.push(level);
        }
        assert!(largest < step_limit, "{name} step {largest}");
        for total in dc {
            assert!((total / 4_800_000.0).abs() < 0.0001, "{name} DC");
        }
        for window in envelope.as_chunks::<300>().0 {
            let db = 20.0 * rms(window).log10();
            assert!((-32.0..=-28.0).contains(&db), "{name} 30 s level {db}");
        }
        // A worn patch can recur every turn (1.8 s at 33⅓ rpm), just as rail joints
        // and breaking waves have their own deliberate rhythm.
        if !matches!(name, "vinyl" | "train" | "waves") {
            check_envelope(name, &mut envelope);
        }
    }
}

#[test]
fn every_sound_has_its_loudness() {
    // Unweighted dBFS, mean power over both channels, full-scale square wave = 0.
    for name in SOUNDS {
        let mut node = mixer(48_000, 2, &[layer(name, 1.0)]);
        let mut samples = vec![0.0; 2 * 48_000 * 15];
        node.process(Block {
            samples: &mut samples,
            channels: 2,
            sample_rate: 48_000,
        });
        let db = 20.0 * rms(&samples).log10();
        assert!((-32.0..=-28.0).contains(&db), "{name} level {db}");
        let width: f32 = samples.as_chunks::<2>().0.iter().map(|[l, r]| (l - r).abs()).sum();
        assert!(width > samples.len() as f32 * 0.001, "{name} has no width");
    }
}

#[test]
fn brown_noise_falls_six_db_per_octave() {
    // Average Hann-windowed power at three frequencies per octave, from 250 to 3000 Hz.
    let mut node = mixer(RATE, 2, &[layer("brown-noise", 1.0)]);
    let samples = render(&mut node, 256 * 640);
    let mut previous = None;
    for octave in 0..4 {
        let mut power = 0.0;
        for bin in [8, 10, 12] {
            let mut basis = [[0.0; 2]; 256];
            for (i, pair) in basis.iter_mut().enumerate() {
                let angle = std::f32::consts::TAU * i as f32 / 256.0;
                let window = 0.5 - 0.5 * angle.cos();
                let (s, c) = (angle * (bin << octave) as f32).sin_cos();
                *pair = [window * c, window * s];
            }
            for block in samples.as_chunks::<512>().0 {
                let mut re = 0.0;
                let mut im = 0.0;
                for ([x, _], [c, s]) in block.as_chunks::<2>().0.iter().zip(&basis) {
                    re += x * c;
                    im += x * s;
                }
                power += re * re + im * im;
            }
        }
        if let Some(last) = previous {
            let db = 10.0 * f32::log10(power / last);
            assert!((-7.0..=-5.0).contains(&db), "octave {octave} slope {db}");
        }
        previous = Some(power);
    }
}

fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0_f32, |max, x| max.max(x.abs()))
}

// Fold the left channel at the mains period, then project onto the fundamental
// and second harmonic. Broad-band dust in nearby bins is not part of the hum.
fn hum_rms(samples: &[f32]) -> f32 {
    let mut cycle = [0.0_f32; 320];
    let periods = samples.as_chunks::<640>().0;
    for period in periods {
        for (sum, [left, _]) in cycle.iter_mut().zip(period.as_chunks::<2>().0) {
            *sum += left;
        }
    }
    let mut power = 0.0_f32;
    for harmonic in [1.0, 2.0] {
        let mut re = 0.0;
        let mut im = 0.0;
        for (i, sample) in cycle.iter().enumerate() {
            let angle = std::f32::consts::TAU * harmonic * i as f32 / 320.0;
            re += sample * angle.cos();
            im += sample * angle.sin();
        }
        power += 2.0 * (re * re + im * im);
    }
    power.sqrt() / (320 * periods.len()) as f32
}

fn high_pass(samples: &mut [f32]) {
    // Second-order Butterworth, 2 kHz at 16 kHz.
    let mut state = [[0.0; 2]; 2];
    for frame in samples.as_chunks_mut::<2>().0 {
        for (x, [s1, s2]) in frame.iter_mut().zip(&mut state) {
            let input = 0.569_035_6 * *x;
            let y = input + *s1;
            *s1 = *s2 - 2.0 * input + 0.942_809 * y;
            *s2 = input - y / 3.0;
            *x = y;
        }
    }
}

fn contrast(samples: &[f32], window: usize, trim: usize) -> f32 {
    let mut levels: Vec<_> = samples.chunks_exact(window).map(rms).collect();
    levels.sort_unstable_by(f32::total_cmp);
    20.0 * (levels[levels.len() - trim - 1] / levels[trim]).log10()
}

#[test]
fn sounds_have_their_character() {
    for name in ["vinyl", "fire", "waves", "cafe"] {
        let mut node = mixer(16_000, 2, &[layer(name, 1.0)]);
        let mut samples = vec![0.0; 16_000 * 2 * 20];
        node.process(Block {
            samples: &mut samples,
            channels: 2,
            sample_rate: 16_000,
        });
        // Ignore the initial fade when measuring natural variation.
        let sound = &mut samples[16_000..];
        let level = rms(sound);
        let crest = peak(sound) / level;
        match name {
            "vinyl" => {
                let hum = hum_rms(sound);
                let dust = (level * level - hum * hum).sqrt();
                let db = 20.0 * (hum / dust).log10();
                assert!((-23.0..=-17.0).contains(&db), "hum relative to dust {db} dB");
                assert!(crest >= 5.0, "vinyl crest {crest}");
                let ticks = sound
                    .as_chunks::<320>()
                    .0
                    .iter()
                    .filter(|&block| peak(block) > 5.0 * level)
                    .count();
                assert!(
                    (39..=137).contains(&ticks),
                    "{ticks} prominent 10 ms intervals in 19.5 s"
                );
            }
            "fire" => {
                assert!(crest >= 6.0, "fire crest {crest}");
                // Compare upper and lower deciles of 100 ms windows, so a lone pop cannot pass.
                let bursts = contrast(sound, 3_200, 19);
                assert!(bursts > 6.0, "crackle bursts {bursts} dB above the bed");
            }
            "waves" => {
                let swell = contrast(sound, 16_000, 0);
                high_pass(sound);
                let foam = contrast(sound, 16_000, 0);
                assert!((8.0..=12.0).contains(&swell), "swell {swell} dB");
                assert!(foam > swell + 2.0, "foam {foam} dB, swell {swell} dB");
            }
            "cafe" => {
                // A second spans several syllables. Discard the two extremes at each end
                // so an isolated cup strike cannot supply the movement of a whole table.
                let murmur = contrast(sound, 32_000, 2);
                assert!(murmur > 1.0, "change in conversation level {murmur} dB");
            }
            _ => unreachable!(),
        }
    }
}

#[test]
fn own_volume() {
    let mut curve = EqCurve::flat();
    curve.bands[3].on = true;
    curve.bands[3].gain_db = 12.0;
    curve.preamp_db = 6.0;
    let settings = DspSettings {
        eq: Some(curve),
        gain_mode: GainMode::Track,
        preamp_db: 9.0,
        volume: 0.5,
        ..Default::default()
    };
    let mut chain = Chain::new(&settings, RATE, 2);
    let tags = ReplayGain {
        track_db: Some(-12.0),
        ..Default::default()
    };
    chain.set_track(tags, false);
    chain.begin_crossfade(tags, 4096, 0);
    chain.set_ambient(&[layer("rain", 0.5)]);
    let mut samples = [0.0; 8192];
    chain.process_pair(
        Block {
            samples: &mut samples,
            channels: 2,
            sample_rate: RATE,
        },
        &mut [0.0; 8192],
        |_| {},
    );
    let reference = render(&mut mixer(RATE, 2, &[layer("rain", 1.0)]), 4096);
    assert!(rms(&reference) > 0.01);
    for (&got, want) in samples.iter().zip(reference) {
        assert!((got - want / 64.0).abs() < 1e-6);
    }
}

#[test]
fn three_layers_at_once() {
    let layers = [layer("wind", 1.0), layer("cafe", 0.8), layer("fire", 0.9)];
    let mut mix = mixer(RATE, 2, &layers);
    let mut got = render(&mut mix, 731);
    mix.set_layers(&[
        layers[2].clone(),
        layer("missing", 1.0),
        layers[0].clone(),
        layers[1].clone(),
    ]);
    got.extend(render(&mut mix, 4_000));
    let mut sum = vec![0.0; got.len()];
    for item in layers {
        let part = render(&mut mixer(RATE, 2, &[item]), 4_731);
        for (total, x) in sum.iter_mut().zip(part) {
            *total += x;
        }
    }
    for (actual, expected) in got.into_iter().zip(sum) {
        assert!((actual - expected).abs() < 1e-6);
    }
}

#[test]
fn layers_fade() {
    let mut node = mixer(RATE, 2, &[layer("rain", 1.0)]);
    let mut reference = mixer(RATE, 2, &[layer("rain", 1.0)]);
    let mut other = mixer(RATE, 2, &[layer("wind", 1.0)]);
    let initial = render(&mut node, 2400);
    assert!(rms(&initial[..200]) < 0.003 && rms(&initial[4400..]) > 0.015);
    render(&mut reference, 2400);
    render(&mut other, 2400);
    node.set_layers(&[layer("wind", 1.0)]);
    let cross = render(&mut node, 2400);
    let old = render(&mut reference, 2400);
    let new = render(&mut mixer(RATE, 2, &[layer("wind", 1.0)]), 2400);
    for (i, &x) in cross.iter().enumerate() {
        let angle = (i / 2 + 1) as f32 * std::f32::consts::FRAC_PI_2 / 2400.0;
        assert!((x - old[i] * angle.cos() - new[i]).abs() < 1e-5);
    }
    node.set_layers(&[layer("wind", 0.5)]);
    let changed = render(&mut node, 2400);
    let full = render(&mut other, 2400);
    assert!(rms(&changed[..200]) > rms(&full[..200]) * 0.97);
    assert!((rms(&changed[4798..]) - rms(&full[4798..]) * 0.125).abs() < 1e-6);
    node.set_layers(&[]);
    let tail = render(&mut node, 2500);
    assert!(rms(&tail[..1000]) > 0.001);
    assert_eq!(&tail[4800..], &[0.0; 200]);
}

#[test]
fn any_rate_and_channels() {
    let layers = SOUNDS.map(|name| layer(name, 1.0));
    for rate in [8_000, 11_025, 44_100, 48_000, 96_000, 192_000] {
        for channels in 1..=8 {
            let mut node = mixer(rate, channels, &layers);
            let mut block = vec![0.0; channels * 2053];
            node.process(Block {
                samples: &mut block,
                channels,
                sample_rate: rate,
            });
            assert!(rms(&block) > 0.0001);
            for frame in block.chunks_exact(channels) {
                for (i, &sample) in frame.iter().enumerate() {
                    assert!(sample.is_finite() && sample.abs() < 1.0);
                    assert_eq!(sample, frame[i % 2]);
                }
            }
        }
    }
}
