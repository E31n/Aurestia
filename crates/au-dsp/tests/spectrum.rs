use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use au_dsp::spectrum::{Analyzer, Frame};

const RATE: u32 = 48_000;
const BARS: usize = 32;
const TAU: f32 = std::f32::consts::TAU;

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

// SAFETY: every method forwards the original pointer and layout to System unchanged. `record` only touches
// thread-local counters and never allocates.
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
        // SAFETY: the pointer and layout came from this allocator and were not freed before, and `new_size` is
        // valid for the allocation.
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

fn render(analyzer: &mut Analyzer, signal: &[f32], fps: f32) -> Vec<Frame> {
    let mut frames = Vec::new();
    let mut start = 0_usize;
    let mut index = 0_usize;
    while start < signal.len() {
        index += 1;
        let end = ((index as f64 / f64::from(fps)) * f64::from(RATE)).round() as usize;
        let end = end.min(signal.len());
        if end <= start {
            continue;
        }
        let frame = analyzer.frame(&signal[start..end], 1.0 / fps).clone();
        frames.push(frame);
        start = end;
    }
    frames
}

fn sine(frequency: f32, amplitude: f32, seconds: f32) -> Vec<f32> {
    let len = (seconds * RATE as f32).round() as usize;
    (0..len)
        .map(|index| amplitude * (TAU * frequency * index as f32 / RATE as f32).sin())
        .collect()
}

fn noise(seed: u64, amplitude: f32, seconds: f32) -> Vec<f32> {
    let mut rng = fastrand::Rng::with_seed(seed);
    let len = (seconds * RATE as f32).round() as usize;
    (0..len).map(|_| (rng.f32() * 2.0 - 1.0) * amplitude).collect()
}

fn silence(seconds: f32) -> Vec<f32> {
    let len = (seconds * RATE as f32).round() as usize;
    vec![0.0_f32; len]
}

fn click_track(seconds: f32) -> Vec<f32> {
    let len = (seconds * RATE as f32).round() as usize;
    let mut signal = vec![0.0_f32; len];
    let period = RATE as usize / 2;
    let click_len = RATE as usize * 6 / 100;
    let mut start = 0_usize;
    while start + click_len <= len {
        for (offset, slot) in signal[start..start + click_len].iter_mut().enumerate() {
            let time = offset as f32 / RATE as f32;
            let envelope = (-time / 0.012).exp();
            *slot = 0.6 * envelope * (TAU * 80.0 * time).sin();
        }
        start += period;
    }
    signal
}

fn nearest_bar(frequency: f32, bars: usize) -> usize {
    if bars <= 1 {
        return 0;
    }
    let position = (frequency / 50.0).ln() / (10_000.0_f32 / 50.0).ln();
    let index = (position * (bars - 1) as f32).round() as i32;
    index.clamp(0, (bars - 1) as i32) as usize
}

fn hottest(values: &[f32]) -> usize {
    let mut best = 0_usize;
    for (index, &value) in values.iter().enumerate() {
        if value > values[best] {
            best = index;
        }
    }
    best
}

fn count_hits(frames: &[Frame]) -> usize {
    let mut hits = 0_usize;
    let mut above = false;
    for frame in frames {
        let now = frame.beat >= 0.5;
        if now && !above {
            hits += 1;
        }
        above = now;
    }
    hits
}

fn assert_in_range(frame: &Frame) {
    assert_eq!(frame.bars.len(), BARS);
    assert!(!frame.wave.is_empty());
    for &value in &frame.bars {
        assert!(
            value.is_finite() && (0.0..=1.0).contains(&value),
            "bar out of range: {value}"
        );
    }
    for &value in &frame.wave {
        assert!(
            value.is_finite() && (0.0..=1.0).contains(&value),
            "wave out of range: {value}"
        );
    }
    for (name, value) in [("level", frame.level), ("low", frame.low), ("beat", frame.beat)] {
        assert!(
            value.is_finite() && (0.0..=1.0).contains(&value),
            "{name} out of range: {value}"
        );
    }
}

#[test]
fn display_does_not_repeat_a_bass_peak_or_hold_it_after_the_hit() {
    let mut display = Analyzer::for_display(RATE, 128);
    let mut last_peak = None;
    for hz in [60.0, 440.0, 5000.0] {
        let samples = sine(hz, 0.45, 0.1);
        let bars = &display.frame(&samples, 0.1).bars;
        let peak = hottest(bars);
        assert!(last_peak.is_none_or(|prev| peak > prev));
        last_peak = Some(peak);
        let loud = bars.iter().filter(|&&value| value >= bars[peak] * 0.7).count();
        assert!(loud <= 3, "{hz} Hz fills {loud} adjacent bands");
        assert!(bars[peak] > 0.3);
        let silent = display.frame(&[0.0; 4096], 0.033);
        assert!(silent.bars.iter().all(|&value| value == 0.0));
    }
}

#[test]
fn tone_lights_the_right_bar() {
    for frequency in [60.0_f32, 440.0, 5_000.0] {
        let mut analyzer = Analyzer::new(RATE, BARS);
        let signal = sine(frequency, 0.5, 0.5);
        let frames = render(&mut analyzer, &signal, 60.0);
        let last = &frames[frames.len() - 1];
        let expected = nearest_bar(frequency, BARS);
        let actual = hottest(&last.bars);
        assert_eq!(
            actual, expected,
            "tone at {frequency} Hz lit bar {actual}, expected {expected}"
        );
        assert!(
            last.bars[actual] > 0.9,
            "tone at {frequency} Hz lit bar only to {}",
            last.bars[actual]
        );
        for (index, &value) in last.bars.iter().enumerate() {
            if index != actual {
                assert!(value < 0.8, "tone at {frequency} Hz leaked into bar {index} at {value}");
            }
        }
        assert!(last.level > 0.9, "tone at {frequency} Hz had level {}", last.level);
        if frequency <= 60.0 {
            assert!(last.low > 0.5, "60 Hz tone should lift low, got {}", last.low);
        }
        if frequency >= 5_000.0 {
            assert!(last.low < 0.2, "5 kHz tone should not lift low, got {}", last.low);
        }
        assert_in_range(last);
    }
}

#[test]
fn rises_fast_falls_slow() {
    let bar = nearest_bar(440.0, BARS);
    let mut fall_times = Vec::new();
    for fps in [60.0_f32, 144.0] {
        let mut analyzer = Analyzer::new(RATE, BARS);
        let mut signal = sine(440.0, 0.5, 0.5);
        signal.resize(signal.len() + RATE as usize * 3 / 2, 0.0);
        let frames = render(&mut analyzer, &signal, fps);
        let tone_frames = (0.5 * fps).round() as usize;

        assert!(
            frames[1].bars[bar] > 0.9,
            "at {fps} fps the bar only reached {} after two frames",
            frames[1].bars[bar]
        );
        let steady = frames[tone_frames - 1].bars[bar];
        assert!(steady > 0.95, "at {fps} fps the steady bar was {steady}");

        let mut fall = None;
        for (offset, frame) in frames[tone_frames..].iter().enumerate() {
            if frame.bars[bar] <= 0.05 {
                fall = Some((offset + 1) as f32 / fps);
                break;
            }
        }
        let fall = match fall {
            Some(time) => time,
            None => panic!("at {fps} fps the bar never fell after the tone stopped"),
        };
        assert!((0.4..=0.7).contains(&fall), "at {fps} fps the bar fell in {fall} s");
        fall_times.push(fall);
    }
    assert!(
        (fall_times[0] - fall_times[1]).abs() < 0.08,
        "fall time changed with frame rate: {fall_times:?}"
    );
}

#[test]
fn quiet_and_loud_fill_the_same_range() {
    let seed = 0x51ee_4407;
    let quiet_signal = noise(seed, 0.01, 3.0);
    let loud_signal = noise(seed, 0.8, 3.0);
    let mut quiet_analyzer = Analyzer::new(RATE, BARS);
    let mut loud_analyzer = Analyzer::new(RATE, BARS);
    let quiet_frames = render(&mut quiet_analyzer, &quiet_signal, 60.0);
    let loud_frames = render(&mut loud_analyzer, &loud_signal, 60.0);
    let quiet = &quiet_frames[quiet_frames.len() - 1];
    let loud = &loud_frames[loud_frames.len() - 1];

    let quiet_max = quiet.bars.iter().copied().fold(0.0_f32, f32::max);
    let quiet_min = quiet.bars.iter().copied().fold(1.0_f32, f32::min);
    let loud_max = loud.bars.iter().copied().fold(0.0_f32, f32::max);
    let loud_min = loud.bars.iter().copied().fold(1.0_f32, f32::min);
    assert!(quiet_max > 0.65, "quiet bars topped out at {quiet_max}");
    assert!(loud_max > 0.65, "loud bars topped out at {loud_max}");
    assert!(
        quiet_max - quiet_min > 0.4,
        "quiet bars did not fill a range: {quiet_min}..{quiet_max}"
    );
    assert!(
        loud_max - loud_min > 0.4,
        "loud bars did not fill a range: {loud_min}..{loud_max}"
    );
    assert!(
        (quiet_max - loud_max).abs() < 0.15,
        "quiet max {quiet_max} vs loud max {loud_max}"
    );
    assert!(
        (quiet_min - loud_min).abs() < 0.15,
        "quiet min {quiet_min} vs loud min {loud_min}"
    );
    assert!(
        quiet.level > 0.9 && loud.level > 0.9,
        "quiet level {} vs loud level {}",
        quiet.level,
        loud.level
    );

    // After a loud passage, 3 s of quiet must settle into the same range.
    let mut mixed = noise(0x0b0b_1234, 0.8, 1.0);
    mixed.extend_from_slice(&quiet_signal);
    let mut mixed_analyzer = Analyzer::new(RATE, BARS);
    let mixed_frames = render(&mut mixed_analyzer, &mixed, 60.0);
    let settled = &mixed_frames[mixed_frames.len() - 1];
    let settled_max = settled.bars.iter().copied().fold(0.0_f32, f32::max);
    let settled_min = settled.bars.iter().copied().fold(1.0_f32, f32::min);
    assert!(settled_max > 0.65, "settled quiet bars topped out at {settled_max}");
    assert!(
        (settled_max - quiet_max).abs() < 0.2,
        "settled max {settled_max} vs quiet max {quiet_max}"
    );
    assert!(
        (settled_min - quiet_min).abs() < 0.2,
        "settled min {settled_min} vs quiet min {quiet_min}"
    );
}

#[test]
fn click_track_gives_beats() {
    let track = click_track(4.0);
    for fps in [60.0_f32, 144.0] {
        let mut analyzer = Analyzer::new(RATE, BARS);
        let frames = render(&mut analyzer, &track, fps);
        let hits = count_hits(&frames);
        assert_eq!(hits, 8, "120 BPM click track gave {hits} hits in 4 s at {fps} fps");
    }

    let mut silent = Analyzer::new(RATE, BARS);
    let zeros = silence(2.0);
    let frames = render(&mut silent, &zeros, 60.0);
    assert!(
        frames.iter().all(|frame| frame.beat <= 1.0e-6),
        "silence produced a beat"
    );
}

#[test]
fn steady_loud_sound_gives_no_beats() {
    let mut analyzer = Analyzer::new(RATE, BARS);
    let signal = sine(100.0, 0.95, 3.0);
    let frames = render(&mut analyzer, &signal, 60.0);
    let late_hits = frames[30..].iter().filter(|frame| frame.beat > 0.5).count();
    assert_eq!(late_hits, 0, "steady loud tone produced {late_hits} late beats");
    let last = &frames[frames.len() - 1];
    assert!(last.beat < 0.01, "steady tone kept a beat of {}", last.beat);
}

#[test]
fn quiet_clicks_still_give_beats() {
    let track = click_track(4.0);
    let quiet: Vec<f32> = track.iter().map(|&sample| sample * (0.01 / 0.6)).collect();
    let mut analyzer = Analyzer::new(RATE, BARS);
    let frames = render(&mut analyzer, &quiet, 60.0);
    let hits = count_hits(&frames);
    assert_eq!(hits, 8, "quiet 120 BPM click track gave {hits} hits in 4 s");
}

#[test]
fn silence_returns_to_zero() {
    let mut analyzer = Analyzer::new(RATE, BARS);
    let mut signal = sine(440.0, 0.8, 0.5);
    signal.resize(signal.len() + RATE as usize * 5 / 2, 0.0);
    let frames = render(&mut analyzer, &signal, 60.0);
    let last = &frames[frames.len() - 1];
    for (index, &value) in last.bars.iter().enumerate() {
        assert!(value <= 1.0e-6, "bar {index} stayed at {value} after silence");
    }
    assert!(last.level <= 1.0e-6, "level stayed at {}", last.level);
    assert!(last.low <= 1.0e-6, "low stayed at {}", last.low);
    assert!(last.beat <= 1.0e-6, "beat stayed at {}", last.beat);
    for &value in &last.wave {
        assert!(
            (value - 0.5).abs() <= 1.0e-6,
            "wave did not settle to its centre line: {value}"
        );
    }
}

#[test]
fn odd_input_stays_in_range() {
    let mut analyzer = Analyzer::new(RATE, BARS);
    let empty = analyzer.frame(&[], 1.0 / 60.0).clone();
    assert_in_range(&empty);

    let short = [0.5_f32, -0.25, 0.1];
    let frame = analyzer.frame(&short, 1.0 / 60.0).clone();
    assert_in_range(&frame);

    let invalid = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.3, -0.4];
    let frame = analyzer.frame(&invalid, f32::NAN).clone();
    assert_in_range(&frame);
    let frame = analyzer.frame(&invalid, -1.0).clone();
    assert_in_range(&frame);

    let loud = [16.0_f32; 2048];
    let frame = analyzer.frame(&loud, 1.0 / 60.0).clone();
    assert_in_range(&frame);

    let mut no_bars = Analyzer::new(RATE, 0);
    let frame = no_bars.frame(&short, 1.0 / 60.0).clone();
    assert!(frame.bars.is_empty());
    for &value in &frame.wave {
        assert!(value.is_finite() && (0.0..=1.0).contains(&value));
    }
    assert!(frame.level.is_finite() && (0.0..=1.0).contains(&frame.level));

    let mut odd_rate = Analyzer::new(0, 8);
    let frame = odd_rate.frame(&short, 1.0 / 60.0).clone();
    for &value in &frame.bars {
        assert!(value.is_finite() && (0.0..=1.0).contains(&value));
    }
}

#[test]
fn frame_does_not_allocate_after_new() {
    let mut analyzer = Analyzer::new(RATE, BARS);
    let signal = sine(440.0, 0.5, 0.2);
    let _ = analyzer.frame(&signal[..800], 1.0 / 60.0);
    let allocations = count_allocations(|| {
        for chunk in signal.chunks(800) {
            let _ = analyzer.frame(chunk, 1.0 / 60.0);
        }
        let _ = analyzer.frame(&[], 1.0 / 60.0);
        let _ = analyzer.frame(&[f32::NAN, 0.5], 1.0 / 60.0);
    });
    assert_eq!(allocations, 0, "frame allocated {allocations} times after new");
}
