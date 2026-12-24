//! A lock-free single-producer, single-consumer ring for samples.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

pub(crate) struct Ring {
    data: Vec<AtomicU32>,
    mask: usize,
    /// So much waits at most. The ring has room for twice as much: what plays at once is written while all of the old
    /// still waits.
    capacity: usize,
    write: AtomicUsize,
    read: AtomicUsize,
    /// What lies before this is not played any more. Only the producer moves it.
    first: AtomicUsize,
}

/// Whether `a` lies behind `b`. The indexes only grow, and in the browser they start again at 0 after half a day.
fn after(a: usize, b: usize) -> bool {
    a.wrapping_sub(b).cast_signed() > 0
}

impl Ring {
    /// Holds 200 ms of interleaved samples.
    pub(crate) fn new(sample_rate_hz: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let frames = (sample_rate_hz as usize / 5).max(1);
        let capacity = frames.saturating_mul(channels).clamp(1, 1 << 22);
        let storage = (capacity * 2).next_power_of_two();
        Self {
            data: (0..storage).map(|_| AtomicU32::new(0)).collect(),
            mask: storage - 1,
            capacity,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
            first: AtomicUsize::new(0),
        }
    }

    pub(crate) fn capacity_samples(&self) -> usize {
        self.capacity
    }

    // ---- the producer's side ----

    /// Where the next sample goes.
    pub(crate) fn end(&self) -> usize {
        self.write.load(Ordering::Relaxed)
    }

    /// How many samples will still be played.
    pub(crate) fn waiting_samples(&self) -> usize {
        let read = self.read.load(Ordering::Acquire);
        let first = self.first.load(Ordering::Relaxed);
        self.end().wrapping_sub(if after(first, read) { first } else { read })
    }

    /// Room for what plays after everything that waits.
    pub(crate) fn free_samples(&self) -> usize {
        self.capacity
            .saturating_sub(self.waiting_samples())
            .min(self.room_samples())
    }

    /// Room before the device would read what it must not read yet.
    pub(crate) fn room_samples(&self) -> usize {
        let used = self.end().wrapping_sub(self.read.load(Ordering::Acquire));
        self.data.len().saturating_sub(used)
    }

    /// Writes as many samples as there is room for and returns how many.
    pub(crate) fn push(&self, samples: &[f32]) -> usize {
        let write = self.end();
        let take = samples.len().min(self.room_samples());
        for (offset, sample) in samples.iter().take(take).enumerate() {
            if let Some(cell) = self.data.get(write.wrapping_add(offset) & self.mask) {
                cell.store(sample.to_bits(), Ordering::Relaxed);
            }
        }
        self.write.store(write.wrapping_add(take), Ordering::Release);
        take
    }

    /// Everything before `place` is dropped. Whoever reads goes on there.
    pub(crate) fn begin_at(&self, place: usize) {
        self.first.store(place, Ordering::Release);
    }

    // ---- the device's side ----

    /// Where the device reads next, and where it should read: further on when something was dropped.
    pub(crate) fn places(&self) -> (usize, usize) {
        let read = self.read.load(Ordering::Relaxed);
        let first = self.first.load(Ordering::Acquire);
        (read, if after(first, read) { first } else { read })
    }

    pub(crate) fn available_from(&self, read: usize) -> usize {
        self.write.load(Ordering::Acquire).wrapping_sub(read)
    }

    pub(crate) fn sample(&self, index: usize) -> f32 {
        self.data
            .get(index & self.mask)
            .map_or(0.0, |cell| f32::from_bits(cell.load(Ordering::Relaxed)))
    }

    pub(crate) fn commit_read(&self, next: usize) {
        self.read.store(next, Ordering::Release);
    }
}
