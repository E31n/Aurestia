//! Browser playback (ADR-60).
//!
//! On the page keep a [WebOutput], and transfer its two ports, sample rate and one end of
//! a fresh MessageChannel to the dedicated audio worker. Construct [AudioWorker] there with
//! the local runtime and byte opener. Give the other end to [WebBackend] in the engine worker.
//! The two workers exchange commands and events directly. Only the page needs a user gesture.

mod bridge;
mod effects;
mod sink;

use au_contracts::audio::{PcmTap, TapInfo};
use au_contracts::error::{CoreError, ErrorCode};
use js_sys::Float32Array;
use wasm_bindgen::prelude::*;
use web_sys::{AudioWorkletNode, MessageEvent, MessagePort};

pub use bridge::{AudioWorker, WebBackend};
pub use sink::WebSink;

#[wasm_bindgen(module = "/src/output_web/page.js")]
extern "C" {
    #[wasm_bindgen(catch, js_name = openGraph)]
    async fn open_graph(script: &str, wait: bool) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch, js_name = resumeGraph)]
    async fn resume_graph(graph: &JsValue) -> Result<(), JsValue>;
    #[wasm_bindgen(js_name = graphNode)]
    fn graph_node(graph: &JsValue) -> AudioWorkletNode;
    #[wasm_bindgen(js_name = feedPort)]
    fn feed_port(graph: &JsValue) -> MessagePort;
    #[wasm_bindgen(js_name = pagePort)]
    fn page_port(graph: &JsValue) -> MessagePort;
    #[wasm_bindgen(js_name = isWaiting)]
    fn is_waiting(graph: &JsValue) -> bool;
    #[wasm_bindgen(js_name = setGain)]
    fn set_gain(graph: &JsValue, gain: f32);
    #[wasm_bindgen(js_name = readTap)]
    fn read_tap(graph: &JsValue, length: u32) -> Float32Array;
    #[wasm_bindgen(js_name = closeGraph)]
    fn close_graph(graph: &JsValue);
}

fn unavailable() -> CoreError {
    CoreError::new(ErrorCode::DeviceUnavailable, "browser audio output is unavailable")
}

fn amplitude(volume: f32, muted: bool) -> f32 {
    if muted || !volume.is_finite() {
        0.0
    } else {
        volume.clamp(0.0, 1.0).powi(3)
    }
}

/// A listener never outlives its Rust closure, even when the browser keeps the port alive.
struct Listener {
    port: MessagePort,
    _callback: Closure<dyn FnMut(MessageEvent)>,
}

impl Listener {
    fn new(port: MessagePort, mut receive: impl FnMut(JsValue) + 'static) -> Self {
        let callback = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| receive(event.data()));
        port.set_onmessage(Some(callback.as_ref().unchecked_ref()));
        Self {
            port,
            _callback: callback,
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.port.set_onmessage(None);
        self.port.close();
    }
}

/// The page owns the graph, gesture listeners, output routing and the visualiser's latest dry samples.
pub struct WebOutput {
    graph: JsValue,
    node: AudioWorkletNode,
}

impl WebOutput {
    pub async fn open() -> Result<Self, CoreError> {
        Self::create(false).await
    }

    /// Defer playback until a gesture or an explicit resume, even if autoplay is allowed.
    pub async fn waiting() -> Result<Self, CoreError> {
        Self::create(true).await
    }

    async fn create(wait: bool) -> Result<Self, CoreError> {
        let graph = open_graph(include_str!("worklet.js"), wait)
            .await
            .map_err(|_| unavailable())?;
        Ok(Self {
            node: graph_node(&graph),
            graph,
        })
    }

    pub fn sample_rate_hz(&self) -> u32 {
        self.node.context().sample_rate() as u32
    }

    pub fn node(&self) -> &AudioWorkletNode {
        &self.node
    }

    /// Transfer once. This endpoint connects directly to the worklet.
    pub fn feed_port(&self) -> MessagePort {
        feed_port(&self.graph)
    }

    /// Transfer once. The page and the audio worker use this endpoint for routing, activation and the tap.
    pub fn page_port(&self) -> MessagePort {
        page_port(&self.graph)
    }

    pub fn waiting_for_gesture(&self) -> bool {
        is_waiting(&self.graph)
    }

    pub async fn resume(&self) -> Result<(), CoreError> {
        resume_graph(&self.graph)
            .await
            .map_err(|_| CoreError::new(ErrorCode::BlockedByBrowser, "browser blocked audio playback"))
    }

    /// The page can update the slider immediately while the engine processes the same settings.
    pub fn set_volume(&self, volume: f32, muted: bool) {
        set_gain(&self.graph, amplitude(volume, muted));
    }
}

impl PcmTap for WebOutput {
    fn latest(&self, out: &mut [f32]) -> TapInfo {
        let tail = read_tap(&self.graph, out.len().max(1) as u32);
        let written = tail.length().min(out.len() as u32);
        if written > 0 {
            tail.copy_to(&mut out[..written as usize]);
        }
        TapInfo {
            sample_rate_hz: self.sample_rate_hz(),
            written,
            playing: tail.length() > 0,
        }
    }
}

impl Drop for WebOutput {
    fn drop(&mut self) {
        close_graph(&self.graph);
    }
}
