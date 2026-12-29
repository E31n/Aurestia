#![cfg(test)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use au_contracts::audio::{DspSettings, EqCurve, GainMode};
use au_contracts::model::ReplayGain;
use au_dsp::chain::{Block, Chain};

const RATE: u32 = 48_000;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

thread_local! {
    static ARMED: Cell<bool> = const { Cell::new(false) };
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

struct CountingAllocator;

impl CountingAllocator {
    fn record() {
        let _ = ARMED.try_with(|armed| {
            if armed.get() {
                let _ = ALLOCS.try_with(|allocs| allocs.set(allocs.get() + 1));
            }
        });
    }
}

// SAFETY: every method forwards the original pointer and layout to System unchanged. `record` only touches thread-local
// counters and never allocates.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        Self::record();
        // SAFETY: the caller gives a valid layout for a new allocation.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: the pointer and layout came from this allocator and were not freed before.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        Self::record();
        // SAFETY: the caller gives a valid layout for a new allocation.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        Self::record();
        // SAFETY: the caller gives a live allocation from this allocator and a valid new size.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

struct Disarm;

impl Drop for Disarm {
    fn drop(&mut self) {
        let _ = ARMED.try_with(|armed| armed.set(false));
    }
}

fn count_allocations(run: impl FnOnce()) -> usize {
    ALLOCS.with(|count| count.set(0));
    ARMED.with(|armed| armed.set(true));
    let guard = Disarm;
    run();
    drop(guard);
    ALLOCS.with(|count| count.get())
}

fn process_frames(chain: &mut Chain, samples: &mut [f32], channels: usize, frames_per_block: usize) {
    for block in samples.chunks_mut(frames_per_block * channels) {
        chain.process(Block {
            samples: block,
            channels,
            sample_rate: RATE,
        });
    }
}

fn sine_frames(start_frame: usize, frames: usize) -> Vec<f32> {
    let mut samples = Vec::with_capacity(frames * 2);
    for frame in start_frame..start_frame + frames {
        let sample = 0.5 * (std::f32::consts::TAU * 100.0 * frame as f32 / RATE as f32).sin();
        samples.push(sample);
        samples.push(sample);
    }
    samples
}

fn stereo_frames(left: f32, right: f32, frames: usize) -> Vec<f32> {
    let mut samples = Vec::with_capacity(frames * 2);
    for _ in 0..frames {
        samples.push(left);
        samples.push(right);
    }
    samples
}

fn render_stereo(dsp: &DspSettings, left: f32, right: f32) -> Vec<f32> {
    let mut chain = Chain::new(dsp, RATE, 2);
    let mut samples = stereo_frames(left, right, 8);
    chain.process(Block {
        samples: &mut samples,
        channels: 2,
        sample_rate: RATE,
    });
    samples
}

#[test]
fn flat_settings_change_nothing() {
    let dsp = DspSettings {
        volume: 1.0,
        ..DspSettings::default()
    };
    let mut chain = Chain::new(&dsp, RATE, 2);
    let input: Vec<f32> = (0..4096_usize)
        .map(|index| {
            let frame = index / 2;
            let phase = std::f32::consts::TAU * 440.0 * frame as f32 / RATE as f32;
            if index.is_multiple_of(2) {
                0.5 * phase.sin()
            } else {
                0.25 * phase.sin()
            }
        })
        .collect();
    let mut output = input.clone();
    process_frames(&mut chain, &mut output, 2, 512);
    assert!(
        output
            .iter()
            .zip(&input)
            .all(|(out, original)| out.to_bits() == original.to_bits()),
        "flat settings changed the samples"
    );
}

#[test]
fn changes_do_not_click() {
    let mut chain = Chain::new(
        &DspSettings {
            volume: 1.0,
            ..DspSettings::default()
        },
        RATE,
        2,
    );
    let mut output = sine_frames(0, 960);
    chain.process(Block {
        samples: &mut output,
        channels: 2,
        sample_rate: RATE,
    });
    chain.update(&DspSettings {
        volume: 0.0,
        ..DspSettings::default()
    });
    let mut tail = sine_frames(960, 3 * 960);
    process_frames(&mut chain, &mut tail, 2, 480);
    output.extend(tail);

    // 100 Hz at amplitude 0.5 moves at most 0.5 * 2π * 100 / 48000 ≈ 0.00654 per frame.
    // A 20 ms amplitude ramp at 48 kHz is 960 frames, so the gain moves at most 1/960 ≈ 0.00104
    // per frame, adding at most 0.5 / 960 ≈ 0.00052. Total ≈ 0.00706 < 0.02.
    let mut worst = 0.0_f32;
    for window in output.windows(4).step_by(2) {
        let left_step = (window[2] - window[0]).abs();
        let right_step = (window[3] - window[1]).abs();
        worst = worst.max(left_step).max(right_step);
    }
    assert!(worst < 0.02, "largest sample step was {worst}");
    assert!(
        output[output.len() - 2].abs() < 1e-6,
        "volume did not finish ramping to zero"
    );
}

#[test]
fn fallback_gain_only_applies_when_the_selected_tag_is_absent() {
    for (mode, tag, expected) in [
        (GainMode::Track, None, 0.5),
        (GainMode::Track, Some(0.0), 1.0),
        (GainMode::Off, None, 1.0),
    ] {
        let dsp = DspSettings {
            gain_mode: mode,
            untagged_db: -6.0206,
            volume: 1.,
            ..DspSettings::default()
        };
        let mut chain = Chain::new(&dsp, RATE, 2);
        chain.set_track(
            ReplayGain {
                track_db: tag,
                ..ReplayGain::default()
            },
            false,
        );
        let mut quiet = [0.25; 64];
        chain.process(Block {
            samples: &mut quiet,
            channels: 2,
            sample_rate: RATE,
        });
        let (gain, limiter) = chain.levels();
        assert!((quiet[63] - 0.25 * expected).abs() < 1e-5);
        assert!((gain - expected).abs() < 1e-5);
        assert_eq!(limiter, 1.);
    }
}

#[test]
fn gain_uses_peak() {
    // +9 dB is 10^(9/20) = 2.81838298. With peak 0.9 that would be 2.53654468, but the ceiling allows only
    // 0.89125094 / 0.9 = 0.99027884 (-0.0848 dB). Gain must use the peak from the tags, not wait for the limiter.
    let ceiling = 10.0_f32.powf(-1.0 / 20.0);
    let allowed = ceiling / 0.9;
    let dsp = DspSettings {
        volume: 1.0,
        gain_mode: GainMode::Track,
        ..DspSettings::default()
    };
    let mut chain = Chain::new(&dsp, RATE, 2);
    let tags = ReplayGain {
        track_db: Some(9.0),
        track_peak: Some(0.9),
        ..ReplayGain::default()
    };
    chain.set_track(tags, false);

    // 0.45 * 0.99027884 = 0.44562545. Without the peak reduction, +9 dB would give 1.2683 and the limiter
    // would cap at 0.89125.
    let mut quiet = vec![0.45_f32; 64];
    chain.process(Block {
        samples: &mut quiet,
        channels: 2,
        sample_rate: RATE,
    });
    let expected = 0.45 * allowed;
    for &sample in &quiet {
        assert!((sample - expected).abs() < 1e-5, "got {sample}, expected {expected}");
    }

    let mut loud = vec![0.9_f32; 64];
    chain.process(Block {
        samples: &mut loud,
        channels: 2,
        sample_rate: RATE,
    });
    let peak = loud.iter().fold(0.0_f32, |max, &sample| max.max(sample.abs()));
    assert!(peak <= ceiling + 1e-6, "peak {peak} went above -1 dBFS");
}

#[test]
fn auto_mode() {
    // Track -12 dB = 0.25118864; album -6 dB = 0.50118721. A 0.25 signal becomes
    // 0.25 * 0.50118721 = 0.12529680 next to the same album, 0.25 * 0.25118864 = 0.06279716 otherwise.
    let tags = ReplayGain {
        track_db: Some(-12.0),
        track_peak: None,
        album_db: Some(-6.0),
        album_peak: None,
    };
    let dsp = DspSettings {
        volume: 1.0,
        gain_mode: GainMode::Auto,
        ..DspSettings::default()
    };
    let render = |gain: ReplayGain, same_album: bool| {
        let mut chain = Chain::new(&dsp, RATE, 2);
        chain.set_track(gain, same_album);
        let mut block = vec![0.25_f32; 32];
        chain.process(Block {
            samples: &mut block,
            channels: 2,
            sample_rate: RATE,
        });
        block[31]
    };

    let album = render(tags, true);
    let track = render(tags, false);
    let none = render(ReplayGain::default(), true);
    assert!((album - 0.125_296_8).abs() < 1e-6, "same-album neighbour gave {album}");
    assert!(
        (track - 0.062_797_16).abs() < 1e-6,
        "other-album neighbour gave {track}"
    );
    assert!((none - 0.25).abs() < 1e-6, "no tags gave {none}");
}

#[test]
fn limiter_holds_ceiling() {
    // +12 dB is 10^(12/20) = 3.98107171, so full-scale noise reaches about 4.0 before the limiter.
    // The -1 dBFS ceiling is 0.89125094.
    let dsp = DspSettings {
        volume: 1.0,
        gain_mode: GainMode::Track,
        ..DspSettings::default()
    };
    let mut chain = Chain::new(&dsp, RATE, 2);
    chain.set_track(
        ReplayGain {
            track_db: Some(12.0),
            ..ReplayGain::default()
        },
        false,
    );
    let ceiling = 10.0_f32.powf(-1.0 / 20.0);
    let mut state = 0x1234_5678_u32;
    let mut block = vec![0.0_f32; 2048];
    let mut peak = 0.0_f32;
    for _ in 0..8 {
        for sample in &mut block {
            // xorshift32 gives deterministic full-scale noise in [-1, 1].
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let unit = (state >> 8) as f32 / 16_777_215.0;
            *sample = unit * 2.0 - 1.0;
        }
        chain.process(Block {
            samples: &mut block,
            channels: 2,
            sample_rate: RATE,
        });
        for &sample in &block {
            peak = peak.max(sample.abs());
        }
    }
    assert!(
        peak <= ceiling + 1e-6,
        "limiter let {peak} through, ceiling is {ceiling}"
    );
}

#[test]
fn mono_and_balance() {
    // Balance turns down only the opposite side: at +1 left is 0 and right is unchanged; at -1 the reverse.
    // Mono averages left and right: (0.6 + 0.2) / 2 = 0.4.
    let full = DspSettings {
        volume: 1.0,
        ..DspSettings::default()
    };
    let center = render_stereo(&full, 0.2, 0.6);
    assert!(
        center
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| (frame[0] - 0.2).abs() < 1e-6 && (frame[1] - 0.6).abs() < 1e-6)
    );

    let right = render_stereo(
        &DspSettings {
            balance: 1.0,
            ..full.clone()
        },
        0.2,
        0.6,
    );
    assert!(
        right
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| frame[0].abs() < 1e-6 && (frame[1] - 0.6).abs() < 1e-6)
    );

    let left = render_stereo(
        &DspSettings {
            balance: -1.0,
            ..full.clone()
        },
        0.2,
        0.6,
    );
    assert!(
        left.as_chunks::<2>()
            .0
            .iter()
            .all(|frame| (frame[0] - 0.2).abs() < 1e-6 && frame[1].abs() < 1e-6)
    );

    let mono = render_stereo(
        &DspSettings {
            mono: true,
            ..full.clone()
        },
        0.6,
        0.2,
    );
    assert!(
        mono.as_chunks::<2>()
            .0
            .iter()
            .all(|frame| (frame[0] - 0.4).abs() < 1e-6 && (frame[1] - 0.4).abs() < 1e-6)
    );

    // Mono runs first, then balance: 0.4 on both sides with balance +0.5 leaves [0.2, 0.4].
    let mono_right = render_stereo(
        &DspSettings {
            mono: true,
            balance: 0.5,
            ..full.clone()
        },
        0.6,
        0.2,
    );
    assert!(
        mono_right
            .as_chunks::<2>()
            .0
            .iter()
            .all(|frame| (frame[0] - 0.2).abs() < 1e-6 && (frame[1] - 0.4).abs() < 1e-6)
    );

    // After audio has started, balance ramps over 20 ms = 960 frames at 48 kHz.
    // 480 frames into the ramp balance is 0.5, so the left gain is 0.5: 0.4 * 0.5 = 0.2.
    let mut chain = Chain::new(&full, RATE, 2);
    let mut warmup = stereo_frames(0.4, 0.4, 4);
    chain.process(Block {
        samples: &mut warmup,
        channels: 2,
        sample_rate: RATE,
    });
    chain.update(&DspSettings {
        balance: 1.0,
        ..full.clone()
    });
    let mut half = stereo_frames(0.4, 0.4, 480);
    chain.process(Block {
        samples: &mut half,
        channels: 2,
        sample_rate: RATE,
    });
    let last = &half[half.len() - 2..];
    assert!(
        (last[0] - 0.2).abs() < 1e-4 && (last[1] - 0.4).abs() < 1e-4,
        "halfway balance gave {last:?}"
    );
    let mut finish = stereo_frames(0.4, 0.4, 480);
    chain.process(Block {
        samples: &mut finish,
        channels: 2,
        sample_rate: RATE,
    });
    let last = &finish[finish.len() - 2..];
    assert!(
        last[0].abs() < 1e-4 && (last[1] - 0.4).abs() < 1e-4,
        "settled balance gave {last:?}"
    );

    // Mono also ramps: halfway between stereo and mono leaves the 0.6/0.2 pair at 0.5/0.3.
    let mut chain = Chain::new(&full, RATE, 2);
    let mut warmup = stereo_frames(0.6, 0.2, 4);
    chain.process(Block {
        samples: &mut warmup,
        channels: 2,
        sample_rate: RATE,
    });
    chain.update(&DspSettings { mono: true, ..full });
    let mut half = stereo_frames(0.6, 0.2, 480);
    chain.process(Block {
        samples: &mut half,
        channels: 2,
        sample_rate: RATE,
    });
    let last = &half[half.len() - 2..];
    assert!(
        (last[0] - 0.5).abs() < 1e-4 && (last[1] - 0.3).abs() < 1e-4,
        "halfway mono gave {last:?}"
    );
}

#[test]
fn no_allocation_in_process() {
    let dsp = DspSettings {
        volume: 1.0,
        eq: Some(EqCurve::flat()),
        ..DspSettings::default()
    };
    let mut chain = Chain::new(&dsp, RATE, 2);
    chain.set_track(
        ReplayGain {
            track_db: Some(12.0),
            album_db: Some(12.0),
            ..ReplayGain::default()
        },
        true,
    );
    let mut block = vec![0.9_f32; 2048];
    let changed = DspSettings {
        volume: 0.5,
        balance: 0.25,
        mono: true,
        ..dsp
    };

    let allocations = count_allocations(|| {
        for index in 0..1000 {
            if index == 500 {
                chain.update(&changed);
                chain.set_track(
                    ReplayGain {
                        track_db: Some(3.0),
                        ..ReplayGain::default()
                    },
                    false,
                );
            }
            chain.process(Block {
                samples: &mut block,
                channels: 2,
                sample_rate: RATE,
            });
        }
    });
    assert_eq!(allocations, 0, "the audio path allocated {allocations} times");
}

#[test]
fn invalid_overlay_samples_do_not_mute_the_other_channel() {
    let mut chain = Chain::new(
        &DspSettings {
            volume: 1.0,
            ..Default::default()
        },
        RATE,
        2,
    );
    let mut samples = [0.0; 4];
    chain.process_with(
        Block {
            samples: &mut samples,
            channels: 2,
            sample_rate: RATE,
        },
        |block| block.samples.copy_from_slice(&[f32::NAN, 0.5, 0.25, f32::INFINITY]),
    );
    assert_eq!(samples, [0.0, 0.5, 0.25, 0.0]);
}
