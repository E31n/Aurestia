//! The desktop output sink, backed by cpal.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use au_contracts::error::CoreError;
use au_contracts::rt::{Runtime, TaskHandle};
use cpal::traits::StreamTrait;

use super::consumer::AtomicStats;
use super::cpal_stream::{
    FAULT_CHANGED, FAULT_LOST, FAULT_ROUTE, OpenedStream, map_cpal_error, open_output_stream, prefill,
};
use super::producer::Producer;
use super::ring::Ring;
use super::{OutputStats, Sink, StreamInfo};

pub struct CpalSink {
    rt: Arc<dyn Runtime>,
    device: Option<String>,
    preferred_rate: Option<u32>,
    preferred_channels: Option<usize>,
    stats: Arc<AtomicStats>,
    active: Option<TaskHandle>,
    info: Option<StreamInfo>,
}

impl CpalSink {
    pub fn new(rt: Arc<dyn Runtime>) -> Self {
        Self {
            rt,
            device: None,
            preferred_rate: None,
            preferred_channels: None,
            stats: Arc::new(AtomicStats::default()),
            active: None,
            info: None,
        }
    }

    /// Selects a device by the key from an `OutputDevice`. `None` follows the system default.
    pub fn with_device(mut self, device: Option<String>) -> Self {
        self.device = device;
        self
    }

    /// Asks the device to run at this rate, for example the file's rate. It falls back to its own
    /// rate when unsupported; the returned `StreamInfo` reports what it really runs at.
    pub fn with_sample_rate(mut self, sample_rate_hz: u32) -> Self {
        self.preferred_rate = (sample_rate_hz > 0).then_some(sample_rate_hz);
        self
    }

    pub fn with_channels(mut self, channels: usize) -> Self {
        self.preferred_channels = (channels > 0).then_some(channels);
        self
    }

    pub fn stats(&self) -> OutputStats {
        self.stats.snapshot()
    }

    pub fn underruns(&self) -> u64 {
        self.stats.snapshot().underruns
    }

    pub fn stream_info(&self) -> Option<StreamInfo> {
        self.info
    }
}

impl Sink for CpalSink {
    fn start(
        &mut self,
        render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>,
    ) -> Result<StreamInfo, CoreError> {
        self.stop();
        let stats = Arc::new(AtomicStats::default());
        let supervisor = Supervisor::open(
            Arc::clone(&self.rt),
            self.device.clone(),
            self.preferred_rate,
            self.preferred_channels,
            render,
            Arc::clone(&stats),
        )?;
        let info = supervisor.info;
        let handle = self.rt.spawn(
            "au-audio-output",
            Box::pin(async move {
                supervisor.run().await;
            }),
        );
        self.stats = stats;
        self.info = Some(info);
        self.active = Some(handle);
        Ok(info)
    }

    fn stop(&mut self) {
        self.active = None;
        self.info = None;
    }
}

struct Supervisor {
    rt: Arc<dyn Runtime>,
    selected_key: Option<String>,
    preferred_rate: Option<u32>,
    preferred_channels: Option<usize>,
    stream: Option<cpal::Stream>,
    producer: Producer,
    ring: Arc<Ring>,
    info: StreamInfo,
    stats: Arc<AtomicStats>,
    fault: Arc<AtomicU8>,
    current_key: String,
    loss_announced: bool,
}

impl Supervisor {
    fn open(
        rt: Arc<dyn Runtime>,
        selected_key: Option<String>,
        preferred_rate: Option<u32>,
        preferred_channels: Option<usize>,
        render: Box<dyn FnMut(&mut [f32], StreamInfo) + Send>,
        stats: Arc<AtomicStats>,
    ) -> Result<Self, CoreError> {
        let fault = Arc::new(AtomicU8::new(0));
        let OpenedStream {
            stream,
            ring,
            info,
            key,
        } = open_output_stream(
            selected_key.as_deref(),
            preferred_rate,
            preferred_channels,
            &stats,
            &fault,
        )?;
        let mut producer = Producer::new(render, info, Arc::clone(&ring));
        prefill(&mut producer, &ring, info.channels);
        stream.play().map_err(map_cpal_error)?;
        Ok(Self {
            rt,
            selected_key,
            preferred_rate,
            preferred_channels,
            stream: Some(stream),
            producer,
            ring,
            info,
            stats,
            fault,
            current_key: key,
            loss_announced: false,
        })
    }

    async fn run(mut self) {
        loop {
            let bits = self.fault.swap(0, Ordering::AcqRel);
            let route_fault = bits & (FAULT_ROUTE | FAULT_LOST) != 0;
            if route_fault {
                self.handle_route_fault();
            }
            #[cfg(not(windows))]
            {
                if !route_fault && bits & FAULT_CHANGED != 0 {
                    super::devices::publish_change(super::devices::DeviceChange::Changed);
                }
            }

            if self.stream.is_some() {
                for _ in 0..32 {
                    if self.fault.load(Ordering::Acquire) != 0 {
                        break;
                    }
                    if self.producer.fill_once() == 0 {
                        break;
                    }
                }
                self.rt.sleep_ms(5).await;
            } else {
                self.rt.sleep_ms(250).await;
                self.reopen();
            }
        }
    }

    fn handle_route_fault(&mut self) {
        if self.reopen() || self.loss_announced {
            return;
        }
        self.loss_announced = true;
        #[cfg(not(windows))]
        {
            if !self.current_key.is_empty() {
                super::devices::publish_change(super::devices::DeviceChange::Lost(self.current_key.clone()));
            }
            super::devices::publish_change(super::devices::DeviceChange::Changed);
        }
    }

    fn reopen(&mut self) -> bool {
        self.stream = None;
        self.fault.store(0, Ordering::Release);
        let opened = open_output_stream(
            self.selected_key.as_deref(),
            self.preferred_rate,
            self.preferred_channels,
            &self.stats,
            &self.fault,
        );
        let Ok(OpenedStream {
            stream,
            ring,
            info,
            key,
        }) = opened
        else {
            return false;
        };
        self.producer.reconfigure(Arc::clone(&ring), info);
        prefill(&mut self.producer, &ring, info.channels);
        if stream.play().is_err() {
            return false;
        }
        let old_key = std::mem::replace(&mut self.current_key, key);
        self.ring = ring;
        self.info = info;
        self.stream = Some(stream);
        self.loss_announced = false;
        #[cfg(windows)]
        drop(old_key);
        #[cfg(not(windows))]
        {
            if old_key != self.current_key && self.selected_key.is_none() {
                super::devices::publish_change(super::devices::DeviceChange::DefaultChanged(
                    self.current_key.clone(),
                ));
            }
            super::devices::publish_change(super::devices::DeviceChange::Changed);
        }
        true
    }
}
