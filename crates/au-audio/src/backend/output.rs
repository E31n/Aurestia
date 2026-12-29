//! Device selection and lifetime. Only the sink's producer shares the pipeline with control.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::audio::OutputDevice;
use au_contracts::error::CoreError;
use au_contracts::rt::Runtime;
use tokio::sync::{broadcast, watch};

use crate::output::{DeviceChange, Place, Sink, StreamInfo};
use crate::pipeline::Pipeline;

pub(super) struct Output {
    sink: Box<dyn Sink>,
    devices: watch::Sender<Vec<OutputDevice>>,
    pipeline: Arc<Mutex<Pipeline>>,
    active: Option<Arc<AtomicBool>>,
    pub changes: broadcast::Receiver<DeviceChange>,
    pub info: StreamInfo,
    pub key: Option<String>,
    pub wish: Option<String>,
}

impl Output {
    pub fn new(sink: Box<dyn Sink>, devices: watch::Sender<Vec<OutputDevice>>, pipeline: Pipeline) -> Self {
        Self {
            changes: sink.watch(),
            sink,
            devices,
            pipeline: Arc::new(Mutex::new(pipeline)),
            active: None,
            info: StreamInfo {
                sample_rate_hz: 48_000,
                channels: 2,
            },
            key: None,
            wish: None,
        }
    }

    pub fn pipeline(&self) -> MutexGuard<'_, Pipeline> {
        self.pipeline.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn running(&self) -> bool {
        self.active.is_some()
    }

    pub fn start(&mut self, rt: Arc<dyn Runtime>, rate: Option<u32>) -> Result<(), CoreError> {
        if self.running() {
            return Ok(());
        }
        let devices = self.devices.borrow();
        let selected = self
            .wish
            .clone()
            .filter(|key| devices.iter().any(|device| device.key == *key));
        drop(devices);
        self.sink.prefer(selected, rate);
        let active = Arc::new(AtomicBool::new(true));
        let alive = active.clone();
        let pipeline = self.pipeline.clone();
        let info = self.sink.start(Box::new(move |ask| {
            let mut pipe = pipeline.lock().unwrap_or_else(PoisonError::into_inner);
            // A cancelled producer can still be in its last poll while a new device starts.
            if !alive.load(Ordering::Acquire) {
                return Place::Next;
            }
            pipe.render(ask, rt.mono_ms())
        }))?;
        self.info = info;
        self.key = self.sink.device();
        self.active = Some(active);
        Ok(())
    }

    // Enumeration describes the device default. The opened stream may have
    // negotiated the recording's rate instead, or kept the preceding song's.
    fn annotate_rate(&self, devices: &mut [OutputDevice]) -> bool {
        let Some(key) = &self.key else { return false };
        let Some(device) = devices.iter_mut().find(|device| &device.key == key) else {
            return false;
        };
        let rate = Some(self.info.sample_rate_hz);
        if device.sample_rate_hz == rate {
            return false;
        }
        device.sample_rate_hz = rate;
        true
    }

    pub fn publish_rate(&self) -> Option<Vec<OutputDevice>> {
        self.devices
            .send_if_modified(|devices| self.annotate_rate(devices))
            .then(|| self.devices.borrow().clone())
    }

    pub fn refresh(&mut self) -> Vec<OutputDevice> {
        let mut devices = self.sink.devices();
        if let Some(key) = self.sink.device() {
            self.key = Some(key);
        }
        self.annotate_rate(&mut devices);
        self.devices.send_replace(devices.clone());
        devices
    }

    pub fn stop(&mut self) {
        if let Some(active) = self.active.take() {
            active.store(false, Ordering::Release);
            self.sink.stop();
        }
        self.key = None;
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop();
    }
}
