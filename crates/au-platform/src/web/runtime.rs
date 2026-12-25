//! Tasks belong to the event loop that spawned them.

use au_contracts::ids::UnixMs;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use js_sys::{Date, Promise};
use tokio::sync::oneshot;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;

#[wasm_bindgen(inline_js = r#"
export function clock() { return performance.timeOrigin + performance.now(); }
export function delay(ms) {
    let id;
    const ready = new Promise(resolve => { id = setTimeout(resolve, ms); });
    return {ready, cancel() { clearTimeout(id); }};
}
"#)]
extern "C" {
    fn clock() -> f64;
    type Timer;
    fn delay(ms: u32) -> Timer;
    #[wasm_bindgen(method, getter, structural)]
    fn ready(this: &Timer) -> Promise;
    #[wasm_bindgen(method, structural)]
    fn cancel(this: &Timer);
}

struct Pending(Timer);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

#[derive(Clone, Copy, Default)]
pub struct WebRuntime;

impl Runtime for WebRuntime {
    fn spawn(&self, _name: &'static str, mut task: BoxFut<'static, ()>) -> TaskHandle {
        let (stop, stopped) = oneshot::channel();
        spawn_local(async move {
            tokio::select! {
                biased;
                // Detaching drops the sender without sending a stop.
                result = stopped => if result.is_err() { task.await; },
                () = &mut task => {}
            }
        });
        TaskHandle::new(move || {
            let _ = stop.send(());
        })
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        let until = self.mono_ms().saturating_add(ms);
        Box::pin(async move {
            loop {
                // Browsers convert the timeout to a signed 32-bit integer. Even sleep(0) yields a turn.
                let remaining = until.saturating_sub(WebRuntime.mono_ms());
                let timer = Pending(delay(remaining.min(i32::MAX as u64) as u32));
                let _ = timer.0.ready().await;
                if WebRuntime.mono_ms() >= until {
                    break;
                }
            }
        })
    }

    fn unix_ms(&self) -> UnixMs {
        Date::now() as UnixMs
    }

    fn mono_ms(&self) -> u64 {
        clock() as u64
    }
}
