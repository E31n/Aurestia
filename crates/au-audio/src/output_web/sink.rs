//! The audio worker owns the producer. Worklet receipts are its clock, even in a throttled tab.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::audio::{OutputDevice, OutputKind, PcmTap};
use au_contracts::error::CoreError;
use au_dsp::chain::Block;
use js_sys::{Array, Float32Array};
use tokio::sync::broadcast;
use wasm_bindgen::prelude::*;
use web_sys::MessagePort;

use super::{Listener, unavailable};
use crate::output::{Ask, DeviceChange, Place, Render, Sink, StreamInfo, device_key, device_kind, diff_devices};
use crate::short::ShortSounds;

const DEFAULT: &str = "default";

struct Producer {
    render: Render,
    info: StreamInfo,
    sent: u64,
    scratch: Vec<f32>,
}

impl Producer {
    fn fill(&mut self, feed: &MessagePort, generation: &Cell<u32>, played: u64) -> Result<(), JsValue> {
        // Sent minus consumed also counts samples crossing the port. Never fill twice for a delayed receipt.
        let mut ahead = self.sent.saturating_sub(played) as usize;
        let target = self.scratch.len() / 2;
        let chunk = (self.info.sample_rate_hz as usize / 100).max(1);
        let mut written = 0;
        let mut replaced = false;
        let mut transferred = 0;
        while ahead < target {
            let frames = chunk.min(target - ahead);
            let samples = &mut self.scratch[written..written + frames * 2];
            samples.fill(0.0);
            let place = (self.render)(Ask {
                samples,
                info: self.info,
                ahead,
            });
            if place == Place::Now {
                // The reset block itself belongs to the new generation.
                generation.set(generation.get().wrapping_add(1));
                self.scratch.copy_within(written..written + frames * 2, 0);
                // A second reset in one refill must not keep the worker in an unbounded loop.
                if replaced {
                    transferred = 0;
                    written = frames * 2;
                    self.sent = frames as u64;
                    break;
                }
                replaced = true;
                self.sent = 0;
                transferred = 0;
                ahead = 0;
                written = 0;
            }
            ahead += frames;
            self.sent += frames as u64;
            written += frames * 2;
            // Let a pause or seek reach the worklet while the remainder of the 400 ms is still rendering.
            if replaced && written - transferred >= chunk * 2 * 4 {
                self.post(feed, generation.get(), transferred, written)?;
                transferred = written;
            }
        }
        self.post(feed, generation.get(), transferred, written)
    }

    fn post(&self, feed: &MessagePort, generation: u32, start: usize, end: usize) -> Result<(), JsValue> {
        if start < end {
            let pcm = Float32Array::from(&self.scratch[start..end]);
            let message = Array::of2(&generation.into(), &pcm);
            feed.post_message_with_transferable(&message, &Array::of1(&pcm.buffer()))?;
        }
        Ok(())
    }
}

struct Devices {
    list: Vec<OutputDevice>,
    // Browser identifiers never travel to the engine.
    ids: Vec<String>,
}

impl Devices {
    fn new(rate: u32) -> Self {
        Self {
            list: vec![OutputDevice {
                key: DEFAULT.to_owned(),
                name: String::new(),
                kind: OutputKind::Unknown,
                is_default: true,
                sample_rate_hz: Some(rate),
            }],
            ids: vec![String::new()],
        }
    }
}

pub(super) struct Output {
    feed: MessagePort,
    page: Option<MessagePort>,
    rate: u32,
    generation: Cell<u32>,
    producer: RefCell<Option<Producer>>,
    active: RefCell<Option<String>>,
    devices: RefCell<Devices>,
    changes: broadcast::Sender<DeviceChange>,
    pub tap: RefCell<Option<Arc<dyn PcmTap>>>,
    pub pending_tap: Cell<bool>,
    mono: RefCell<Vec<f32>>,
    effects: RefCell<Option<ShortSounds>>,
    outstanding: Cell<u8>,
}

impl Output {
    pub fn devices(&self) -> Vec<OutputDevice> {
        self.devices.borrow().list.clone()
    }

    pub fn update(&self, entries: Array) {
        let mut devices = Devices::new(self.rate);
        for entry in entries.iter() {
            let pair = Array::from(&entry);
            let Some(id) = pair.get(0).as_string() else { continue };
            let name = pair.get(1).as_string().unwrap_or_default();
            devices.list.push(OutputDevice {
                key: device_key("web", &id),
                kind: device_kind(&name),
                name,
                is_default: false,
                sample_rate_hz: None,
            });
            devices.ids.push(id);
        }
        let changes = diff_devices(&self.devices.borrow().list, &devices.list);
        self.devices.replace(devices);
        for change in changes {
            let lost = matches!(&change, DeviceChange::Lost(key) if self.active.borrow().as_ref() == Some(key));
            if lost {
                self.stop();
            }
            let _ = self.changes.send(change);
        }
    }

    pub fn set_effects(&self, sounds: ShortSounds) {
        self.effects.replace(Some(sounds));
    }

    pub fn sound(&self, path: String, volume: f32) {
        if let Some(sounds) = self.effects.borrow().as_ref() {
            sounds.play(path, volume);
        }
        self.fill_effects();
    }

    // Two 10 ms blocks. The worklet returns a credit for each consumed block, even without music.
    // In particular the last block can finish after the mixer has gone idle.
    fn fill_effects(&self) {
        let effects = self.effects.borrow();
        let Some(sounds) = effects.as_ref() else { return };
        while self.outstanding.get() < 2 && sounds.busy() {
            let mut samples = vec![0.0; (self.rate as usize / 100).max(1) * 2];
            sounds.mix(Block {
                samples: &mut samples,
                channels: 2,
                sample_rate: self.rate,
            });
            let pcm = Float32Array::from(samples.as_slice());
            let message = Array::of2(&"effect".into(), &pcm);
            if self
                .feed
                .post_message_with_transferable(&message, &Array::of1(&pcm.buffer()))
                .is_err()
            {
                break;
            }
            self.outstanding.set(self.outstanding.get() + 1);
        }
    }

    pub fn volume(&self, gain: f32) {
        let _ = self.feed.post_message(&Array::of2(&"gain".into(), &gain.into()));
        if let Some(page) = &self.page {
            let _ = page.post_message(&Array::of2(&"gain".into(), &gain.into()));
        }
    }

    pub fn selected(&self, generation: u32, ok: bool) {
        if self.generation.get() != generation || self.active.borrow().is_none() {
            return;
        }
        if !ok
            || self
                .feed
                .post_message(&Array::of2(&"start".into(), &generation.into()))
                .is_err()
        {
            self.lost();
        }
    }

    fn lost(&self) {
        let old = self.active.take();
        self.stop();
        if let Some(key) = old {
            let _ = self.changes.send(DeviceChange::Lost(key));
        }
    }

    fn receipt(&self, data: JsValue) {
        let report = Array::from(&data);
        if report.get(0).as_string().as_deref() == Some("effect") {
            self.outstanding.set(self.outstanding.get().saturating_sub(1));
            self.fill_effects();
            return;
        }
        if report.get(0).as_f64() != Some(f64::from(self.generation.get())) {
            return;
        }
        let Some(played) = report.get(1).as_f64() else { return };
        let result = self
            .producer
            .borrow_mut()
            .as_mut()
            .map(|producer| producer.fill(&self.feed, &self.generation, played as u64));
        if let Some(Err(_)) = result {
            self.lost();
            return;
        }
        // Use the music-only monitor from the pipeline. Limit a stalled page to one outstanding snapshot.
        if let (Some(page), Some(tap)) = (&self.page, self.tap.borrow().as_ref())
            && !self.pending_tap.get()
        {
            let mut mono = self.mono.borrow_mut();
            let info = tap.latest(&mut mono);
            let pcm = Float32Array::from(&mono[..info.written as usize]);
            let message = Array::of2(&"tap".into(), &pcm);
            self.pending_tap.set(
                page.post_message_with_transferable(&message, &Array::of1(&pcm.buffer()))
                    .is_ok(),
            );
        }
    }

    fn stop(&self) {
        self.active.take();
        self.producer.take();
        self.generation.set(self.generation.get().wrapping_add(1));
        let _ = self.feed.post_message(&Array::of2(&"stop".into(), &JsValue::NULL));
        if let Some(page) = &self.page {
            let _ = page.post_message(&Array::of1(&"clear".into()));
        }
    }
}

pub struct WebSink {
    pub(super) output: Rc<Output>,
    preferred: Option<String>,
    _receipts: Listener,
}

impl WebSink {
    /// A standalone producer on the system output. Use AudioWorker to connect a page and device selection too.
    pub fn new(feed: MessagePort, sample_rate_hz: u32) -> Self {
        Self::connected(feed, sample_rate_hz, None)
    }

    pub(super) fn connected(feed: MessagePort, rate: u32, page: Option<MessagePort>) -> Self {
        let output = Rc::new(Output {
            feed: feed.clone(),
            page,
            rate,
            generation: Cell::new(0),
            producer: RefCell::default(),
            active: RefCell::default(),
            devices: RefCell::new(Devices::new(rate)),
            changes: broadcast::channel(64).0,
            tap: RefCell::default(),
            pending_tap: Cell::new(false),
            mono: RefCell::new(vec![0.0; 4_096]),
            effects: RefCell::default(),
            outstanding: Cell::new(0),
        });
        let state = output.clone();
        Self {
            output,
            preferred: None,
            _receipts: Listener::new(feed, move |report| state.receipt(report)),
        }
    }
}

impl Sink for WebSink {
    fn devices(&self) -> Vec<OutputDevice> {
        self.output.devices()
    }

    fn watch(&self) -> broadcast::Receiver<DeviceChange> {
        self.output.changes.subscribe()
    }

    fn device(&self) -> Option<String> {
        self.output.active.borrow().clone()
    }

    fn prefer(&mut self, device: Option<String>, _sample_rate_hz: Option<u32>) {
        self.preferred = device;
    }

    fn start(&mut self, render: Render) -> Result<StreamInfo, CoreError> {
        self.stop();
        let output = &self.output;
        let devices = output.devices.borrow();
        let key = self.preferred.as_deref().unwrap_or(DEFAULT);
        let index = devices
            .list
            .iter()
            .position(|device| device.key == key)
            .ok_or_else(unavailable)?;
        let info = StreamInfo {
            sample_rate_hz: output.rate,
            channels: 2,
        };
        let frames = (output.rate as usize * 400 / 1_000).max(1);
        let generation = output.generation.get();
        // The first render is triggered by a port reply, after the control task has installed the song.
        if let Some(page) = &output.page {
            page.post_message(&Array::of3(
                &"select".into(),
                &generation.into(),
                &devices.ids[index].as_str().into(),
            ))
        } else {
            output
                .feed
                .post_message(&Array::of2(&"start".into(), &generation.into()))
        }
        .map_err(|_| unavailable())?;
        output.active.replace(Some(key.to_owned()));
        output.producer.replace(Some(Producer {
            render,
            info,
            sent: 0,
            scratch: vec![0.0; frames * 2],
        }));
        Ok(info)
    }

    fn stop(&mut self) {
        self.output.stop();
    }
}

impl Drop for WebSink {
    fn drop(&mut self) {
        self.stop();
    }
}
