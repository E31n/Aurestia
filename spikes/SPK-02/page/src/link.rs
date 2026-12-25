//! The worker, and the sound graph that only a page can build.

use std::cell::RefCell;

use js_sys::Array;
use spk02_shared::{ToPage, ToWorker, pack, unpack};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    AudioContext, AudioContextLatencyCategory, AudioContextOptions, AudioWorkletNode, MessageChannel, MessageEvent,
    MessagePort, Worker, WorkerOptions,
};

thread_local! {
    static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) };
    static SOUND: RefCell<Option<Worker>> = const { RefCell::new(None) };
    static AUDIO: RefCell<Option<AudioContext>> = const { RefCell::new(None) };
}

/// One worker for everything with `?one`, else a second one that only decodes and plays.
fn alone() -> bool {
    let search = web_sys::window().and_then(|window| window.location().search().ok());
    search.is_some_and(|search| search.contains("one"))
}

pub fn start(hear: fn(ToPage, u32, f64)) {
    match open("engine", hear) {
        Ok(worker) => WORKER.set(Some(worker)),
        Err(error) => web_sys::console::error_1(&error),
    }
}

fn open(name: &str, hear: fn(ToPage, u32, f64)) -> Result<Worker, JsValue> {
    let options = WorkerOptions::new();
    options.set_name(name);
    let worker = Worker::new_with_options("./worker_loader.js", &options)?;
    let listen = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
        let data = event.data();
        let bytes = data
            .dyn_ref::<js_sys::ArrayBuffer>()
            .map_or(0, |buffer| buffer.byte_length());
        let began = crate::now();
        match unpack::<ToPage>(&data) {
            Ok(message) => {
                // A worker hears nothing before it says that it is there.
                let next = match message {
                    ToPage::Ready { .. } if !alone() => open("sound", hear).map(|worker| SOUND.set(Some(worker))),
                    ToPage::Ready { .. } | ToPage::SoundReady => {
                        spawn_local(async {
                            if let Err(error) = sound().await {
                                web_sys::console::error_1(&error);
                            }
                        });
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if let Err(error) = next {
                    web_sys::console::error_1(&error);
                }
                hear(message, bytes, crate::now() - began);
            }
            Err(why) => web_sys::console::error_1(&why.into()),
        }
    });
    worker.set_onmessage(Some(listen.as_ref().unchecked_ref()));
    listen.forget();
    Ok(worker)
}

pub fn send(message: &ToWorker) {
    let sent = pack(message).map_err(JsValue::from).and_then(|buffer| {
        WORKER.with_borrow(|worker| match worker {
            Some(worker) => worker.post_message_with_transfer(&buffer, &Array::of1(&buffer)),
            None => Err("there is no worker".into()),
        })
    });
    if let Err(error) = sent {
        web_sys::console::error_1(&error);
    }
}

/// One end of a channel goes to the worklet, the other one to the worker. The page is not in between.
async fn sound() -> Result<(), JsValue> {
    let options = AudioContextOptions::new();
    options.set_latency_hint(&AudioContextLatencyCategory::Playback.into());
    let audio = AudioContext::new_with_context_options(&options)?;
    JsFuture::from(audio.audio_worklet()?.add_module("./worklet.js")?).await?;
    let node = AudioWorkletNode::new(&audio, "player")?;
    node.connect_with_audio_node(&audio.destination())?;
    let channel = MessageChannel::new()?;
    node.port()?
        .post_message_with_transferable(&channel.port1(), &Array::of1(&channel.port1()))?;
    let give = |to: &'static std::thread::LocalKey<RefCell<Option<Worker>>>, what: JsValue, port: MessagePort| {
        to.with_borrow(|worker| match worker {
            Some(worker) => worker.post_message_with_transfer(&what, &Array::of1(&port)),
            None => Ok(()),
        })
    };
    if alone() {
        give(&WORKER, JsValue::NULL, channel.port2())?;
    } else {
        give(&SOUND, JsValue::NULL, channel.port2())?;
        // Play, pause and seek go from the engine straight to the sound.
        let orders = MessageChannel::new()?;
        give(&SOUND, "engine".into(), orders.port1())?;
        give(&WORKER, "sound".into(), orders.port2())?;
    }
    AUDIO.set(Some(audio));
    Ok(())
}

/// A browser starts sound only after a click or a key.
pub fn resume() {
    AUDIO.with_borrow(|audio| {
        if let Some(audio) = audio {
            let _ = audio.resume();
        }
    });
}

pub fn ask_to_persist() {
    spawn_local(async {
        let asked = web_sys::window().and_then(|window| window.navigator().storage().persist().ok());
        let granted = match asked {
            Some(asked) => JsFuture::from(asked).await.ok().and_then(|answer| answer.as_bool()),
            None => None,
        };
        send(&ToWorker::Persisted { granted });
    });
}
