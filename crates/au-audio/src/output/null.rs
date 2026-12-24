//! A sink on the test clock. It plays into memory.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use au_contracts::audio::{OutputDevice, OutputKind};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{Runtime, TaskHandle};
use tokio::sync::broadcast;

use super::consumer::{AtomicStats, DeviceConsumer};
use super::devices::{DeviceChange, diff_devices, find_device, next_device};
use super::producer::Producer;
use super::ring::Ring;
use super::{OutputStats, Render, Sink, StreamInfo};

/// Every clone is the same sink, so a test can hand one over and still look inside. It ends with the last of them.
#[derive(Clone)]
pub struct NullSink {
    rt: Arc<dyn Runtime>,
    /// What its devices run at. `None`: at whatever is preferred.
    sample_rate_hz: Option<u32>,
    channels: usize,
    block_frames: Option<usize>,
    changes: broadcast::Sender<DeviceChange>,
    state: Arc<Mutex<State>>,
}

struct State {
    devices: Vec<OutputDevice>,
    preferred_device: Option<String>,
    preferred_rate_hz: Option<u32>,
    plays_on: Option<String>,
    playing: Option<TaskHandle>,
    stats: Arc<AtomicStats>,
    recorded: Vec<f32>,
    stalled: bool,
}

impl NullSink {
    /// Two channels at the preferred rate, or at 48 kHz.
    pub fn new(rt: Arc<dyn Runtime>) -> Self {
        Self::build(rt, None, 2)
    }

    /// Runs at this format, whatever is preferred.
    pub fn with_format(rt: Arc<dyn Runtime>, sample_rate_hz: u32, channels: usize) -> Self {
        Self::build(rt, Some(sample_rate_hz.max(1)), channels.max(1))
    }

    fn build(rt: Arc<dyn Runtime>, sample_rate_hz: Option<u32>, channels: usize) -> Self {
        let speakers = OutputDevice {
            key: "dev:null".to_owned(),
            name: "Null".to_owned(),
            kind: OutputKind::Speakers,
            is_default: true,
            sample_rate_hz,
        };
        Self {
            rt,
            sample_rate_hz,
            channels,
            block_frames: None,
            changes: broadcast::channel(64).0,
            state: Arc::new(Mutex::new(State {
                devices: vec![speakers],
                preferred_device: None,
                preferred_rate_hz: None,
                plays_on: None,
                playing: None,
                stats: Arc::default(),
                recorded: Vec::new(),
                stalled: false,
            })),
        }
    }

    /// The pretend device takes so many frames at once, instead of 10 ms.
    pub fn with_block_frames(mut self, block_frames: usize) -> Self {
        self.block_frames = Some(block_frames.max(1));
        self
    }

    /// What was heard since the last `start`.
    pub fn recorded(&self) -> Vec<f32> {
        self.state().recorded.clone()
    }

    pub fn stats(&self) -> OutputStats {
        self.state().stats.snapshot()
    }

    pub fn underruns(&self) -> u64 {
        self.stats().underruns
    }

    /// Pretends that nobody gets to fill the ring.
    pub fn set_stalled(&self, stalled: bool) {
        self.state().stalled = stalled;
    }

    /// Pretends that devices came, went, or that the user chose another default. As with real ones, the sound follows a
    /// new default while the old device is still there, and ends when its device is gone.
    pub fn set_devices(&self, devices: Vec<OutputDevice>) {
        let mut state = self.state();
        let changes = diff_devices(&state.devices, &devices);
        state.plays_on = state
            .plays_on
            .take()
            .and_then(|key| next_device(&devices, &key, state.preferred_device.as_deref()))
            .map(|device| device.key.clone());
        state.devices = devices;
        if state.plays_on.is_none() {
            state.playing = None;
        }
        drop(state);
        for change in changes {
            let _ = self.changes.send(change);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Sink for NullSink {
    fn devices(&self) -> Vec<OutputDevice> {
        self.state().devices.clone()
    }

    fn watch(&self) -> broadcast::Receiver<DeviceChange> {
        self.changes.subscribe()
    }

    fn device(&self) -> Option<String> {
        self.state().plays_on.clone()
    }

    fn prefer(&mut self, device: Option<String>, sample_rate_hz: Option<u32>) {
        let mut state = self.state();
        state.preferred_device = device;
        state.preferred_rate_hz = sample_rate_hz;
    }

    fn start(&mut self, render: Render) -> Result<StreamInfo, CoreError> {
        self.stop();
        let mut state = self.state();
        let device = find_device(&state.devices, state.preferred_device.as_deref())
            .map(|device| device.key.clone())
            .ok_or_else(|| CoreError::new(ErrorCode::DeviceUnavailable, "no such output device"))?;
        let info = StreamInfo {
            sample_rate_hz: self.sample_rate_hz.or(state.preferred_rate_hz).unwrap_or(48_000),
            channels: self.channels,
        };
        let stats = Arc::new(AtomicStats::default());
        let ring = Arc::new(Ring::new(info.sample_rate_hz, info.channels));
        let producer = Producer::new(render, info, Arc::clone(&ring), Arc::clone(&stats));
        let consumer = DeviceConsumer::new(info.sample_rate_hz, info.channels, Arc::clone(&stats));
        let block_frames = self.block_frames.unwrap_or(info.sample_rate_hz as usize / 100).max(1);
        state.plays_on = Some(device);
        state.stats = stats;
        state.recorded.clear();
        state.stalled = false;
        let playing = play(
            Arc::clone(&self.rt),
            Arc::downgrade(&self.state),
            producer,
            consumer,
            ring,
            block_frames,
        );
        state.playing = Some(self.rt.spawn("au-audio-null", Box::pin(playing)));
        Ok(info)
    }

    fn stop(&mut self) {
        let mut state = self.state();
        state.playing = None;
        state.plays_on = None;
    }
}

/// Asks for what fits, plays one block, and waits until that block is over.
async fn play(
    rt: Arc<dyn Runtime>,
    state: Weak<Mutex<State>>,
    mut producer: Producer,
    mut consumer: DeviceConsumer,
    ring: Arc<Ring>,
    block_frames: usize,
) {
    let info = producer.info();
    let mut block = vec![0.0f32; block_frames * info.channels];
    let began = rt.mono_ms();
    let mut frames = 0u64;
    while let Some(state) = state.upgrade() {
        let stalled = lock(&state).stalled;
        while !stalled && producer.fill_once() > 0 {}
        consumer.fill(&ring, &mut block);
        lock(&state).recorded.extend_from_slice(&block);
        drop(state);
        frames += block_frames as u64;
        let over = began + frames * 1000 / u64::from(info.sample_rate_hz);
        rt.sleep_ms(over.saturating_sub(rt.mono_ms()).max(1)).await;
    }
}
