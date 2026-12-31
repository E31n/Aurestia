//! The desktop output sink, backed by cpal.

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use au_contracts::audio::{OutputDevice, OutputStreamInfo};
use au_contracts::error::CoreError;
use au_contracts::rt::{Runtime, TaskHandle};
use cpal::traits::StreamTrait;
use tokio::sync::{broadcast, watch};

use super::consumer::AtomicStats;
use super::cpal_stream::{FAULT_LOST, FAULT_ROUTE, OpenedStream, open_output_stream};
use super::devices::{self, DeviceChange, publish_change};
use super::producer::Producer;
use super::{OutputStats, Render, Sink, StreamInfo};

/// Windows can name the new default device before it takes the unplugged one off its list.
const SETTLE_MS: u64 = 150;

pub struct CpalSink {
    rt: Arc<dyn Runtime>,
    wish: Wish,
    stats: Arc<AtomicStats>,
    plays_on: watch::Sender<PlaysOn>,
    active: Option<TaskHandle>,
}

#[derive(Clone, Default)]
struct Wish {
    device: Option<String>,
    sample_rate_hz: Option<u32>,
}

/// The key of the device that plays now. Every `start` gets its own.
#[derive(Clone, Default)]
struct PlaysOn(Arc<Mutex<Option<ActiveOutput>>>);

struct ActiveOutput {
    stream: OutputStreamInfo,
    callback_frames: Arc<AtomicUsize>,
}

impl PlaysOn {
    fn get(&self) -> Option<OutputStreamInfo> {
        let current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let active = current.as_ref()?;
        let mut info = active.stream.clone();
        info.callback_frames = active.callback_frames.load(Ordering::Relaxed);
        Some(info)
    }

    fn set(&self, opened: Option<&OpenedStream>) {
        let active = opened.map(|s| ActiveOutput {
            stream: OutputStreamInfo {
                device_key: s.key.clone(),
                api: s.api,
                sample_rate_hz: s.info.sample_rate_hz,
                channels: s.info.channels,
                sample_bits: s.format.bits_per_sample(),
                floating_point: s.format.is_float(),
                callback_frames: 0,
            },
            callback_frames: s.callback_frames.clone(),
        });
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = active;
    }
}

impl CpalSink {
    pub fn new(rt: Arc<dyn Runtime>) -> Self {
        Self {
            rt,
            wish: Wish::default(),
            stats: Arc::default(),
            plays_on: watch::Sender::new(PlaysOn::default()),
            active: None,
        }
    }

    pub fn stats(&self) -> OutputStats {
        self.stats.snapshot()
    }
}

impl Sink for CpalSink {
    fn stream_probe(&self) -> Option<super::StreamProbe> {
        let state = self.plays_on.subscribe();
        Some(Box::new(move || state.borrow().get()))
    }

    fn devices(&self) -> Vec<OutputDevice> {
        devices::devices()
    }

    fn watch(&self) -> broadcast::Receiver<DeviceChange> {
        devices::watch()
    }

    fn device(&self) -> Option<String> {
        self.plays_on.borrow().get().map(|s| s.device_key)
    }

    fn prefer(&mut self, device: Option<String>, sample_rate_hz: Option<u32>) {
        self.wish = Wish { device, sample_rate_hz };
    }

    fn start(&mut self, render: Render) -> Result<StreamInfo, CoreError> {
        self.stop();
        let stats = Arc::new(AtomicStats::default());
        let fault = Arc::new(AtomicU8::new(0));
        let opened = self.wish.open(&stats, &fault)?;
        let info = opened.info;
        self.plays_on.borrow().set(Some(&opened));
        let supervisor = Supervisor {
            rt: Arc::clone(&self.rt),
            wish: self.wish.clone(),
            producer: Producer::new(render, info, Arc::clone(&opened.ring), Arc::clone(&stats)),
            stats: Arc::clone(&stats),
            fault,
            plays_on: self.plays_on.borrow().clone(),
        };
        self.stats = stats;
        self.active = Some(self.rt.spawn("au-audio-output", Box::pin(supervisor.run(opened))));
        Ok(info)
    }

    fn stop(&mut self) {
        self.active = None;
        // The old supervisor may finish after stop. It can only update its
        // own route, never the probe for a later stream.
        self.plays_on.send_replace(PlaysOn::default());
    }
}

impl Wish {
    fn open(&self, stats: &Arc<AtomicStats>, fault: &Arc<AtomicU8>) -> Result<OpenedStream, CoreError> {
        open_output_stream(self.device.as_deref(), self.sample_rate_hz, stats, fault)
    }
}

struct Supervisor {
    rt: Arc<dyn Runtime>,
    wish: Wish,
    producer: Producer,
    stats: Arc<AtomicStats>,
    fault: Arc<AtomicU8>,
    plays_on: PlaysOn,
}

impl Supervisor {
    async fn run(mut self, mut opened: OpenedStream) {
        loop {
            self.producer.prefill();
            if opened.stream.play().is_ok() {
                self.feed().await;
            }
            let OpenedStream { stream, key, .. } = opened;
            drop(stream);
            match self.follow(&key).await {
                Some(next) => opened = next,
                None => {
                    self.plays_on.set(None);
                    // The watcher of Windows may have said so before.
                    publish_change(DeviceChange::Lost(key));
                    publish_change(DeviceChange::Changed);
                    return;
                }
            }
        }
    }

    /// Keeps enough ready until the stream breaks.
    async fn feed(&mut self) {
        loop {
            let faults = self.fault.swap(0, Ordering::AcqRel);
            if faults & (FAULT_ROUTE | FAULT_LOST) != 0 {
                return;
            }
            #[cfg(not(windows))]
            if faults & super::cpal_stream::FAULT_CHANGED != 0 {
                publish_change(DeviceChange::Changed);
            }
            for _ in 0..32 {
                if self.fault.load(Ordering::Acquire) != 0 || self.producer.fill_once() == 0 {
                    break;
                }
            }
            self.rt.sleep_ms(5).await;
        }
    }

    /// The stream broke. If its device is still there, the user chose another default or another format, and the sound
    /// follows. If the device is gone, nothing may go on.
    async fn follow(&mut self, key: &str) -> Option<OpenedStream> {
        self.rt.sleep_ms(SETTLE_MS).await;
        self.fault.store(0, Ordering::Release);
        devices::next_device(&devices::devices(), key, self.wish.device.as_deref())?;
        let opened = self.wish.open(&self.stats, &self.fault).ok()?;
        self.producer.reconfigure(Arc::clone(&opened.ring), opened.info);
        self.plays_on.set(Some(&opened));
        #[cfg(not(windows))]
        {
            if opened.key != key {
                publish_change(DeviceChange::DefaultChanged(opened.key.clone()));
            }
            publish_change(DeviceChange::Changed);
        }
        Some(opened)
    }
}
