//! The player of desktop and browser. All mutations, including sink calls, belong to one runtime task.

mod control;
mod output;
mod stream;

use std::sync::Arc;

use au_contracts::audio::{
    AmbientLayer, AudioBackend, AudioEvents, DspSettings, OutputDevice, PcmTap, PlayItem, PlayToken, Span,
};
use au_contracts::rt::{Runtime, TaskHandle};
use au_dsp::chain::LengthNode;
use au_dsp::silence::SilenceGate;
use au_dsp::stretch::Stretcher;
use tokio::sync::{mpsc, watch};

use crate::bytes::ByteOpener;
use crate::output::Sink;
use crate::pipeline::Pipeline;
use crate::short::ShortSounds;
use crate::tap::Tap;
use control::Control;

enum Command {
    Start(Arc<dyn AudioEvents>),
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

pub struct RustAudio {
    send: mpsc::UnboundedSender<Command>,
    devices: watch::Receiver<Vec<OutputDevice>>,
    tap: Arc<Tap>,
    _task: TaskHandle,
}

impl RustAudio {
    #[allow(
        clippy::new_ret_no_self,
        reason = "the public constructor returns the platform-independent backend"
    )]
    pub fn new(rt: Arc<dyn Runtime>, sink: Box<dyn Sink>, open: Arc<dyn ByteOpener>) -> Arc<dyn AudioBackend> {
        Self::with_length_nodes(rt, sink, open, Box::new(SilenceGate::new()), Box::new(Stretcher::new()))
    }

    /// Exercise the same rendering path with nodes of different lengths and delays.
    #[doc(hidden)]
    pub fn with_length_nodes(
        rt: Arc<dyn Runtime>,
        sink: Box<dyn Sink>,
        open: Arc<dyn ByteOpener>,
        gate: Box<dyn LengthNode>,
        stretch: Box<dyn LengthNode>,
    ) -> Arc<dyn AudioBackend> {
        let tap = Arc::new(Tap::new(sink.stream_probe()));
        let sounds = ShortSounds::new(rt.clone(), open.clone());
        let pipeline = Pipeline::new(tap.clone(), sounds.mixer(), gate, stretch);
        let (send, commands) = mpsc::unbounded_channel();
        let (changes, devices) = watch::channel(sink.devices());
        let control = Control::new(rt.clone(), sink, open, changes, sounds, pipeline);
        let task = rt.spawn("au-audio-control", Box::pin(control.run(commands)));
        Arc::new(Self {
            send,
            devices,
            tap,
            _task: task,
        })
    }

    fn queue(&self, command: Command) {
        let _ = self.send.send(command);
    }
}

impl AudioBackend for RustAudio {
    fn start(&self, events: Arc<dyn AudioEvents>) {
        self.queue(Command::Start(events));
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
        self.devices.borrow().clone()
    }

    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        Some(self.tap.clone())
    }
}
