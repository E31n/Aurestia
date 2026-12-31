//! A single writer keeps the mono samples. Only the part that has reached the device is published.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use au_contracts::audio::{PcmTap, TapInfo};

// Leave room in front of the reader for the output ring, including at high device rates.
const CAPACITY: usize = 1 << 18;

pub(crate) struct Tap {
    stream: Option<crate::output::StreamProbe>,
    samples: Box<[AtomicU32]>,
    version: AtomicUsize,
    rate: AtomicU32,
    gain: AtomicU32,
    limiter: AtomicU32,
    end: AtomicUsize,
    available: AtomicUsize,
}

impl Tap {
    pub(crate) fn new(stream: Option<crate::output::StreamProbe>) -> Self {
        Self {
            stream,
            samples: (0..CAPACITY).map(|_| AtomicU32::new(0)).collect(),
            version: AtomicUsize::new(0),
            rate: AtomicU32::new(0),
            gain: AtomicU32::new(f32::NAN.to_bits()),
            limiter: AtomicU32::new(1f32.to_bits()),
            end: AtomicUsize::new(0),
            available: AtomicUsize::new(0),
        }
    }

    pub(crate) fn write(&self, start: u64, stereo: &[f32]) {
        for (offset, &[left, right]) in stereo.as_chunks::<2>().0.iter().enumerate() {
            let index = (start as usize).wrapping_add(offset) % CAPACITY;
            self.samples[index].store(((left + right) * 0.5).to_bits(), Ordering::Relaxed);
        }
    }

    pub(crate) fn meter(&self, (gain, limiter): (f32, f32)) {
        self.limiter.store(limiter.to_bits(), Ordering::Relaxed);
        self.gain.store(gain.to_bits(), Ordering::Release);
    }

    pub(crate) fn publish(&self, rate: u32, end: u64, available: u64) {
        self.version.fetch_add(1, Ordering::AcqRel);
        self.rate.store(rate, Ordering::Relaxed);
        self.end.store(end as usize, Ordering::Relaxed);
        self.available
            .store(available.min((CAPACITY / 2) as u64) as usize, Ordering::Relaxed);
        self.version.fetch_add(1, Ordering::Release);
    }
}

impl PcmTap for Tap {
    fn output_stream(&self) -> Option<au_contracts::audio::OutputStreamInfo> {
        self.stream.as_ref()?()
    }

    fn levels(&self) -> Option<(f32, f32)> {
        let gain = f32::from_bits(self.gain.load(Ordering::Acquire));
        let limiter = f32::from_bits(self.limiter.load(Ordering::Relaxed));
        (gain.is_finite() && self.available.load(Ordering::Relaxed) > 0).then_some((gain, limiter))
    }

    fn latest(&self, out: &mut [f32]) -> TapInfo {
        // A visualiser can miss a frame. It must never wait for the producer, even on a seek.
        for _ in 0..2 {
            let before = self.version.load(Ordering::Acquire);
            if !before.is_multiple_of(2) {
                continue;
            }
            let sample_rate_hz = self.rate.load(Ordering::Relaxed);
            let available = self.available.load(Ordering::Relaxed);
            let written = out.len().min(available);
            let start = self.end.load(Ordering::Relaxed).wrapping_sub(written);
            for (i, sample) in out.iter_mut().take(written).enumerate() {
                *sample = f32::from_bits(self.samples[start.wrapping_add(i) % CAPACITY].load(Ordering::Relaxed));
            }
            std::sync::atomic::fence(Ordering::Acquire);
            if self.version.load(Ordering::Relaxed) == before {
                return TapInfo {
                    sample_rate_hz,
                    written: written as u32,
                    playing: available > 0,
                };
            }
        }
        TapInfo::default()
    }
}
