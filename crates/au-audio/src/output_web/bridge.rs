//! One ordered port per direction between the workers. MessagePack preserves 64-bit tokens and private stream data.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::audio::{
    AmbientLayer, AudioBackend, AudioEvent, AudioEvents, DspSettings, OutputDevice, PcmTap, PlayItem, PlayToken, Span,
};
use au_contracts::rt::Runtime;
use js_sys::{Array, Uint8Array};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::*;
use web_sys::MessagePort;

use super::effects::Effects;
use super::sink::Output;
use super::{Listener, WebSink, amplitude};
use crate::backend::RustAudio;
use crate::bytes::ByteOpener;
use crate::short::ShortSounds;

#[derive(Serialize, Deserialize)]
enum Command {
    Start,
    Load(Box<PlayItem>, u32, bool),
    Preload(Option<Box<PlayItem>>),
    Play,
    Pause,
    Stop,
    Seek(PlayToken, u32, u32),
    Dsp(DspSettings),
    Loop(Option<Span>),
    Ambient(Vec<AmbientLayer>),
    Sound(String, f32),
    Output(Option<String>),
}

fn send(port: &MessagePort, message: &impl Serialize) {
    let Ok(bytes) = rmp_serde::to_vec_named(message) else {
        tracing::error!("could not encode an audio message");
        return;
    };
    let packet = Uint8Array::from(bytes.as_slice());
    if port
        .post_message_with_transferable(&packet, &Array::of1(&packet.buffer()))
        .is_err()
    {
        tracing::error!("could not send an audio message");
    }
}

fn receive<T: serde::de::DeserializeOwned>(data: JsValue) -> Option<T> {
    let bytes = data.dyn_into::<Uint8Array>().ok()?.to_vec();
    match rmp_serde::from_slice(&bytes) {
        Ok(value) => Some(value),
        Err(_) => {
            tracing::error!("invalid audio message");
            None
        }
    }
}

#[derive(Default)]
struct Inbox {
    events: RefCell<Option<Arc<dyn AudioEvents>>>,
    devices: RefCell<Vec<OutputDevice>>,
}

/// The engine worker never waits for decoding or touches the sound graph.
pub struct WebBackend {
    inbox: Rc<Inbox>,
    link: Listener,
}

impl WebBackend {
    pub fn new(commands: MessagePort) -> Self {
        let inbox = Rc::new(Inbox::default());
        let state = inbox.clone();
        let link = Listener::new(commands, move |data| {
            if let Some(event) = receive::<AudioEvent>(data) {
                if let AudioEvent::OutputsChanged { devices } = &event {
                    state.devices.replace(devices.clone());
                }
                if let Some(events) = state.events.borrow().as_ref() {
                    events.on(event);
                }
            }
        });
        Self { inbox, link }
    }

    fn queue(&self, command: Command) {
        send(&self.link.port, &command);
    }
}

impl AudioBackend for WebBackend {
    fn start(&self, events: Arc<dyn AudioEvents>) {
        self.inbox.events.replace(Some(events));
        self.queue(Command::Start);
    }

    fn load(&self, item: PlayItem, start_ms: u32, autoplay: bool) {
        self.queue(Command::Load(Box::new(item), start_ms, autoplay));
    }

    fn preload_next(&self, item: Option<PlayItem>) {
        self.queue(Command::Preload(item.map(Box::new)));
    }

    fn play(&self) {
        self.queue(Command::Play);
    }

    fn pause(&self) {
        self.queue(Command::Pause);
    }

    fn stop(&self) {
        self.queue(Command::Stop);
    }

    fn seek(&self, token: PlayToken, ms: u32, seq: u32) {
        self.queue(Command::Seek(token, ms, seq));
    }

    fn set_dsp(&self, dsp: DspSettings) {
        self.queue(Command::Dsp(dsp));
    }

    fn set_loop(&self, range: Option<Span>) {
        self.queue(Command::Loop(range));
    }

    fn set_ambient(&self, layers: Vec<AmbientLayer>) {
        self.queue(Command::Ambient(layers));
    }

    fn sound(&self, path: String, volume: f32) {
        self.queue(Command::Sound(path, volume));
    }

    fn set_output(&self, device: Option<String>) {
        self.queue(Command::Output(device));
    }

    fn outputs(&self) -> Vec<OutputDevice> {
        self.inbox.devices.borrow().clone()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        // The visualiser is on the page. Its PcmTap is WebOutput.
        None
    }
}

struct Events(MessagePort);

impl AudioEvents for Events {
    fn on(&self, event: AudioEvent) {
        send(&self.0, &event);
    }
}

struct Player {
    audio: Arc<dyn AudioBackend>,
    output: Rc<Output>,
    ready: Cell<bool>,
    pending_play: Cell<bool>,
}

impl Player {
    fn apply(&self, command: Command, events: &MessagePort) {
        match command {
            Command::Start => {
                self.audio.start(Arc::new(Events(events.clone())));
                send(
                    events,
                    &AudioEvent::OutputsChanged {
                        devices: self.output.devices(),
                    },
                );
            }
            Command::Load(item, start, autoplay) => {
                self.pending_play.set(autoplay && !self.ready.get());
                self.audio.load(*item, start, autoplay && self.ready.get());
            }
            Command::Preload(item) => self.audio.preload_next(item.map(|item| *item)),
            Command::Play if self.ready.get() => self.audio.play(),
            Command::Play => self.pending_play.set(true),
            Command::Pause => {
                self.pending_play.set(false);
                self.audio.pause();
            }
            Command::Stop => {
                self.pending_play.set(false);
                self.audio.stop();
            }
            Command::Seek(token, ms, seq) => self.audio.seek(token, ms, seq),
            Command::Dsp(mut settings) => {
                // A single gain on the far side of the queue applies to old and new samples alike.
                self.output.volume(amplitude(settings.volume, settings.muted));
                settings.volume = 1.0;
                settings.muted = false;
                self.audio.set_dsp(settings);
            }
            Command::Loop(range) => self.audio.set_loop(range),
            Command::Ambient(layers) => self.audio.set_ambient(layers),
            Command::Sound(path, volume) => {
                if self.ready.get() {
                    self.output.sound(path, volume);
                }
            }
            Command::Output(device) => self.audio.set_output(device),
        }
    }

    fn page(&self, data: JsValue) {
        let message = Array::from(&data);
        match message.get(0).as_string().as_deref() {
            Some("ready") => {
                self.ready.set(true);
                if self.pending_play.take() {
                    self.audio.play();
                }
            }
            Some("devices") => self.output.update(Array::from(&message.get(1))),
            Some("selected") => {
                if let Some(generation) = message.get(1).as_f64() {
                    self.output
                        .selected(generation as u32, message.get(2).as_bool() == Some(true));
                }
            }
            Some("read") => self.output.pending_tap.set(false),
            _ => {}
        }
    }
}

/// Keep this alive in the dedicated worker for the lifetime of the player.
pub struct AudioWorker {
    _commands: Listener,
    _page: Listener,
}

impl AudioWorker {
    pub fn new(
        rt: Arc<dyn Runtime>,
        opener: Arc<dyn ByteOpener>,
        commands: MessagePort,
        page: MessagePort,
        feed: MessagePort,
        sample_rate_hz: u32,
    ) -> Self {
        // Short effects cannot sit behind the 400 ms music queue or advance its clock.
        let sounds = ShortSounds::new(rt.clone(), opener.clone());
        let effects = Effects::new(rt.as_ref(), sounds, feed.clone(), sample_rate_hz);
        let sink = WebSink::connected(feed, sample_rate_hz, Some(page.clone()), Some(effects));
        let output = sink.output.clone();
        let audio = RustAudio::new(rt, Box::new(sink), opener);
        output.tap.replace(audio.tap());
        let player = Rc::new(Player {
            audio,
            output,
            ready: Cell::new(false),
            pending_play: Cell::new(false),
        });
        player.apply(Command::Dsp(DspSettings::default()), &commands);
        let events = commands.clone();
        let worker = player.clone();
        Self {
            _commands: Listener::new(commands, move |data| {
                if let Some(command) = receive(data) {
                    worker.apply(command, &events);
                }
            }),
            _page: Listener::new(page, move |data| player.page(data)),
        }
    }
}
