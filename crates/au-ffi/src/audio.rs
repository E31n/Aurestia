//! Kotlin callbacks must only post to the player's looper.
use std::sync::Arc;

use au_contracts::audio::{
    AmbientLayer, AudioBackend, AudioEvent, AudioEvents, DspSettings, OutputDevice, PcmTap, PlayItem, PlayToken, Span,
};
use au_contracts::rt::Runtime;

#[uniffi::export(callback_interface)]
pub trait Speaker: Send + Sync {
    fn start(&self, sink: Arc<Ears>);
    fn load(&self, json: String, start_ms: i64, autoplay: bool);
    fn preload(&self, json: String);
    fn play(&self);
    fn pause(&self);
    fn stop(&self);
    fn seek(&self, token: i64, ms: i64, seq: i64);
    fn dsp(&self, json: String);
    fn loop_range(&self, json: String);
    fn ambient(&self, json: String);
    fn sound(&self, path: String, volume: f32);
    fn output(&self, device: Option<String>);
    fn outputs(&self) -> String;
}

#[derive(uniffi::Object)]
pub struct Ears {
    events: Arc<dyn AudioEvents>,
    rt: Arc<dyn Runtime>,
}

#[uniffi::export]
impl Ears {
    pub fn emit(&self, json: String) -> Result<(), crate::BridgeError> {
        let mut event: AudioEvent = serde_json::from_str(&json)?;
        if let AudioEvent::Position { at_mono_ms, .. } = &mut event {
            *at_mono_ms = self.rt.mono_ms();
        }
        self.events.on(event);
        Ok(())
    }
}

pub struct Player(pub Box<dyn Speaker>, pub Arc<dyn Runtime>);

impl AudioBackend for Player {
    fn start(&self, events: Arc<dyn AudioEvents>) {
        self.0.start(Arc::new(Ears {
            events,
            rt: self.1.clone(),
        }));
    }
    fn load(&self, item: PlayItem, start_ms: u32, autoplay: bool) {
        if let Ok(json) = serde_json::to_string(&item) {
            self.0.load(json, start_ms.into(), autoplay);
        }
    }
    fn preload_next(&self, item: Option<PlayItem>) {
        if let Ok(json) = serde_json::to_string(&item) {
            self.0.preload(json);
        }
    }
    fn play(&self) {
        self.0.play();
    }
    fn pause(&self) {
        self.0.pause();
    }
    fn stop(&self) {
        self.0.stop();
    }
    fn seek(&self, token: PlayToken, ms: u32, seq: u32) {
        self.0.seek(token.0 as i64, ms.into(), seq.into());
    }
    fn set_dsp(&self, dsp: DspSettings) {
        if let Ok(json) = serde_json::to_string(&dsp) {
            self.0.dsp(json);
        }
    }
    fn set_loop(&self, range: Option<Span>) {
        if let Ok(json) = serde_json::to_string(&range) {
            self.0.loop_range(json);
        }
    }
    fn set_ambient(&self, layers: Vec<AmbientLayer>) {
        if let Ok(json) = serde_json::to_string(&layers) {
            self.0.ambient(json);
        }
    }
    fn sound(&self, path: String, volume: f32) {
        self.0.sound(path, volume);
    }
    fn set_output(&self, device: Option<String>) {
        self.0.output(device);
    }
    fn outputs(&self) -> Vec<OutputDevice> {
        serde_json::from_str(&self.0.outputs()).unwrap_or_default()
    }
    fn tap(&self) -> Option<Arc<dyn PcmTap>> {
        None
    }
}
