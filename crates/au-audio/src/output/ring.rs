//! A lock-free single-producer, single-consumer ring for samples.

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

pub(crate) struct Ring {
    data: Vec<AtomicU32>,
    mask: usize,
    capacity: usize,
    write: AtomicUsize,
    read: AtomicUsize,
}

impl Ring {
    /// A ring holding 200 ms of interleaved samples.
    pub(crate) fn new(sample_rate_hz: u32, channels: usize) -> Self {
        let channels = channels.max(1);
        let frames = (sample_rate_hz as usize / 5).max(1);
        let capacity = frames.saturating_mul(channels).clamp(1, 1 << 22);
        let storage = capacity.next_power_of_two();
        let data = (0..storage).map(|_| AtomicU32::new(0)).collect();
        Self {
            data,
            mask: storage - 1,
            capacity,
            write: AtomicUsize::new(0),
            read: AtomicUsize::new(0),
        }
    }

    pub(crate) fn capacity_samples(&self) -> usize {
        self.capacity
    }

    pub(crate) fn read_index(&self) -> usize {
        self.read.load(Ordering::Relaxed)
    }

    pub(crate) fn available_from(&self, read: usize) -> usize {
        self.write.load(Ordering::Acquire).wrapping_sub(read)
    }

    pub(crate) fn available_samples(&self) -> usize {
        self.available_from(self.read_index())
    }

    pub(crate) fn free_samples(&self) -> usize {
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        let available = write.wrapping_sub(read);
        self.capacity.saturating_sub(available)
    }

    pub(crate) fn sample(&self, index: usize) -> f32 {
        self.data
            .get(index & self.mask)
            .map_or(0.0, |cell| f32::from_bits(cell.load(Ordering::Relaxed)))
    }

    /// Writes as many samples as fit and returns how many were written.
    pub(crate) fn push(&self, samples: &[f32]) -> usize {
        let write = self.write.load(Ordering::Relaxed);
        let read = self.read.load(Ordering::Acquire);
        let available = write.wrapping_sub(read);
        let free = self.capacity.saturating_sub(available);
        let take = samples.len().min(free);
        for (offset, &sample) in samples.iter().take(take).enumerate() {
            if let Some(cell) = self.data.get(write.wrapping_add(offset) & self.mask) {
                cell.store(sample.to_bits(), Ordering::Relaxed);
            }
        }
        if take > 0 {
            self.write.store(write.wrapping_add(take), Ordering::Release);
        }
        take
    }

    pub(crate) fn commit_read(&self, next: usize) {
        self.read.store(next, Ordering::Release);
    }
}
