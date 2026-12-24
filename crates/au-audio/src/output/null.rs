//! A sink on the test clock that records the rendered output.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::error::CoreError;
use au_contracts::rt::{Runtime, TaskHandle};

use super::consumer::{AtomicStats, DeviceConsumer};
use super::producer::Producer;
use super::ring::Ring;
#[cfg(not(target_family = "wasm"))]
use super::Sink;
use super::StreamInfo;

pub struct NullSink {
    rt: Arc<dyn Runtime>,
    sample_rate_hz: u32,
    channels: usize,
    block_frames: usize,
    stats: Arc<AtomicStats>,
    recorded: Arc<Mutex<Vec<f32>>>,
    stalled: Arc<AtomicBool>,
    tasks: Vec<TaskHandle>,
}

impl NullSink {
    pub fn new(rt: Arc<dyn Runtime>) -> Self {
        Self::with_format(rt, 48_000, 2)
    }

    pub fn with_format(rt: Arc<dyn Runtime>, sample_rate_hz: u32, channels: usize) -> Self {
        let sample_rate_hz = sample_rate_hz.max(1);
        let channels = channels.max(1);
        Self {
            rt,
            sample_rate_hz,
            channels,
            block_frames: ((sample_rate_hz as usize) / 100).max(1),
            stats: Arc::new(AtomicStats::default()),
            recorded: Arc::new(Mutex::new(Vec::new())),
            stalled: Arc::new(AtomicBool::new(false)),
            tasks: Vec::new(),
        }
    }

    pub fn with_block_frames(mut self, block_frames: usize) -> Self {
        self.block_frames = block_frames.max(1);
        self
    }

    /// The samples the pretend device has received, oldest first.
    pub fn recorded(&self) -> Vec<f32> {
        match self.recorded.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    pub fn stats(&self) -> super::OutputStats {
        self.stats.snapshot()
    }

    pub fn underruns(&self) -> u64 {
        self.stats.snapshot().underruns
    }

    /// Simulates a producer that cannot keep up.
    pub fn set_stalled(&self, stalled: bool) {
        self.stalled.store(stalled, Ordering::Release);
    }

    pub fn start(
        &mut self,
        render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>,
    ) -> Result<StreamInfo, CoreError> {
        self.begin(render)
    }

    pub fn stop(&mut self) {
        self.end();
    }

    fn begin(&mut self, render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>) -> Result<StreamInfo, CoreError> {
        self.end();
        let info = StreamInfo {
            sample_rate_hz: self.sample_rate_hz.max(1),
            channels: self.channels.max(1),
        };
        if let Ok(mut recorded) = self.recorded.lock() {
            recorded.clear();
        }
        self.stalled.store(false, Ordering::Release);
        self.stats = Arc::new(AtomicStats::default());

        let ring = Arc::new(Ring::new(info.sample_rate_hz, info.channels));
        let mut producer = Producer::new(render, info, Arc::clone(&ring));
        let frames = ring.capacity_samples() / info.channels;
        producer.prefill((frames * 3 / 4) * info.channels);

        let rt_producer = Arc::clone(&self.rt);
        let ring_producer = Arc::clone(&ring);
        let stalled = Arc::clone(&self.stalled);
        let producer_task = self.rt.spawn(
            "au-audio-null-producer",
            Box::pin(async move {
                loop {
                    if stalled.load(Ordering::Acquire) {
                        rt_producer.sleep_ms(5).await;
                        continue;
                    }
                    for _ in 0..32 {
                        if stalled.load(Ordering::Acquire) || producer.fill_once() == 0 {
                            break;
                        }
                    }
                    rt_producer.sleep_ms(5).await;
                }
            }),
        );

        let rt_device = Arc::clone(&self.rt);
        let ring_device = Arc::clone(&ring);
        let stats = Arc::clone(&self.stats);
        let recorded = Arc::clone(&self.recorded);
        let channels = info.channels;
        let block_frames = self.block_frames.max(1);
        let block_len = block_frames.saturating_mul(channels).max(channels);
        let period_ms = ((block_frames as u64 * 1000) / u64::from(info.sample_rate_hz)).max(1);
        let device_task = self.rt.spawn(
            "au-audio-null-device",
            Box::pin(async move {
                let mut block = vec![0.0f32; block_len];
                let mut consumer = DeviceConsumer::new(info.sample_rate_hz, channels, stats);
                loop {
                    consumer.fill(&ring_device, &mut block);
                    match recorded.lock() {
                        Ok(mut guard) => guard.extend_from_slice(&block),
                        Err(poisoned) => {
                            let mut guard = poisoned.into_inner();
                            guard.extend_from_slice(&block);
                        }
                    }
                    rt_device.sleep_ms(period_ms).await;
                }
            }),
        );

        self.tasks = vec![producer_task, device_task];
        Ok(info)
    }

    fn end(&mut self) {
        self.tasks.clear();
    }
}

#[cfg(not(target_family = "wasm"))]
impl Sink for NullSink {
    fn start(&mut self, render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>) -> Result<StreamInfo, CoreError> {
        self.begin(render)
    }

    fn stop(&mut self) {
        self.end();
    }
}
