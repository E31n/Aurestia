//! The engine of this spike: one worker with the database, the decoder and the sound.

mod samples;
mod sound;
mod store;

use std::cell::RefCell;
use std::collections::VecDeque;

use js_sys::{Array, Function, Promise};
use serde::Serialize;
use spk02_shared::{ToPage, ToWorker, pack, unpack};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{DedicatedWorkerGlobalScope, MessageChannel, MessageEvent, MessagePort};

use crate::sound::Feeder;
use crate::store::Order;

thread_local! {
    static SOUND: RefCell<Option<Feeder>> = const { RefCell::new(None) };
    /// The way to the worker that plays, when that is another one.
    static PLAYER: RefCell<Option<MessagePort>> = const { RefCell::new(None) };
    /// Everybody who pauses, in order. Without this line two of them would take each other's turn, and one never wakes.
    static WAITING: RefCell<VecDeque<Function>> = const { RefCell::new(VecDeque::new()) };
    /// Kept open: a new channel for every pause would cost more than the pause.
    static BREATHER: MessageChannel = {
        let channel = MessageChannel::new().expect("a worker has message channels");
        let next = Closure::<dyn FnMut()>::new(|| {
            if let Some(resolve) = WAITING.with_borrow_mut(VecDeque::pop_front) {
                let _ = resolve.call0(&JsValue::NULL);
            }
        });
        channel.port1().set_onmessage(Some(next.as_ref().unchecked_ref()));
        next.forget();
        channel
    };
}

fn main() {
    console_error_panic_hook::set_once();
    let listen = Closure::<dyn FnMut(MessageEvent)>::new(|event: MessageEvent| receive(&event));
    scope().set_onmessage(Some(listen.as_ref().unchecked_ref()));
    listen.forget();
    if scope().name() == "sound" {
        return tell(&ToPage::SoundReady);
    }
    spawn_local(async {
        let began = now();
        match store::open().await {
            Ok(songs) => {
                tell(&ToPage::Ready {
                    songs,
                    opened_ms: now() - began,
                });
                tell(&ToPage::AskPersist);
            }
            Err(why) => failed("open", &why),
        }
    });
}

fn scope() -> DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

/// Milliseconds, only good for differences within this worker.
fn now() -> f64 {
    scope().performance().map_or(0.0, |clock| clock.now())
}

/// Lets everything that waits, like a tap on pause, have its turn.
async fn breathe() {
    let turn = Promise::new(&mut |resolve, _| {
        WAITING.with_borrow_mut(|waiting| waiting.push_back(resolve));
        // An error here means that the worker is being shut down.
        BREATHER.with(|channel| drop(channel.port2().post_message(&JsValue::NULL)));
    });
    let _ = JsFuture::from(turn).await;
}

fn tell(message: &ToPage) {
    match pack(message) {
        Ok(buffer) => {
            let sent = scope().post_message_with_transfer(&buffer, &Array::of1(&buffer));
            if let Err(error) = sent {
                web_sys::console::error_1(&error);
            }
        }
        Err(why) => web_sys::console::error_1(&why.into()),
    }
}

fn failed(what: &str, why: &impl ToString) {
    tell(&ToPage::Failed {
        what: what.into(),
        why: why.to_string(),
    });
}

fn receive(event: &MessageEvent) {
    // The only messages that are no MessagePack: a port to the worklet, or to the other worker.
    if let Some(port) = event.ports().get(0).dyn_ref::<MessagePort>() {
        match event.data().as_string().as_deref() {
            Some("sound") => PLAYER.set(Some(port.clone())),
            Some("engine") => {
                let listen = Closure::<dyn FnMut(MessageEvent)>::new(|event: MessageEvent| receive(&event));
                port.set_onmessage(Some(listen.as_ref().unchecked_ref()));
                listen.forget();
            }
            _ => SOUND.set(Some(Feeder::new(port.clone()))),
        }
        return;
    }
    match unpack::<ToWorker>(&event.data()) {
        Ok(message) => spawn_local(act(message)),
        Err(why) => failed("read a message", &why),
    }
}

async fn act(message: ToWorker) {
    let what = format!("{message:?}");
    if matches!(
        message,
        ToWorker::Play { .. } | ToWorker::Pause { .. } | ToWorker::Seek { .. }
    ) {
        let passed_on = PLAYER.with_borrow(|player| {
            player.as_ref().map(|player| {
                let buffer = pack(&message)?;
                player
                    .post_message_with_transferable(&buffer, &Array::of1(&buffer))
                    .map_err(|error| format!("{error:?}"))
            })
        });
        match passed_on {
            Some(Ok(())) => return,
            Some(Err(why)) => return failed(&what, &why),
            None => {}
        }
    }
    let done = match message {
        ToWorker::Play { id } => with_sound(|sound| sound.play(true, id)),
        ToWorker::Pause { id } => with_sound(|sound| sound.play(false, id)),
        ToWorker::Seek { ms, id } => with_sound(|sound| sound.seek(ms, id)),
        ToWorker::Import { songs, batch } => store::import(songs, batch).await,
        ToWorker::Rebuild { batch } => store::rebuild(batch).await,
        ToWorker::Search { text, sent } => store::search(&text, Order::Own).map(|(titles, took_ms)| {
            tell(&ToPage::Hits {
                text,
                titles,
                took_ms,
                sent,
            });
        }),
        ToWorker::Race { searches, rank } => store::race(searches, if rank { Order::Rank } else { Order::Own }).await,
        ToWorker::Sample { what, times } => {
            samples::send(what, times).await;
            Ok(())
        }
        ToWorker::Clear => store::clear(),
        ToWorker::Persisted { granted } => {
            tell(&ToPage::PersistKnown { granted });
            Ok(())
        }
    };
    if let Err(why) = done {
        failed(&what, &why);
    }
}

fn with_sound(run: impl FnOnce(&mut Feeder)) -> Result<(), String> {
    SOUND
        .with_borrow_mut(|sound| sound.as_mut().map(run))
        .ok_or_else(|| "there is no sound yet".into())
}

/// How large a value is as MessagePack.
fn size(value: &impl Serialize) -> u32 {
    pack(value).map_or(0, |buffer| buffer.byte_length())
}
