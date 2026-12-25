//! Page-only browser APIs report through a dedicated, transferable port.

use std::sync::Arc;

use au_contracts::engine::SystemWarning;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Battery, Dirs, Network, Platform, SecretStore};
use au_contracts::rt::BoxFut;
use js_sys::{Array, Date};
use tokio::sync::watch;
use wasm_bindgen::prelude::*;
use web_sys::{MessageEvent, MessagePort};

use super::{WebSecrets, browser_error};

// Battery and connection are optional even in a secure context. A browser may also leave a
// persistence request unanswered. Report the conservative answer until it actually grants it.
#[wasm_bindgen(inline_js = r#"
export function observe(port) {
    const listeners = new AbortController();
    const {signal} = listeners;
    const send = (...message) => { if (!signal.aborted) port.postMessage(message); };
    let connection;
    try { connection = navigator.connection; } catch {}
    const network = () => send("network", navigator.onLine, !!connection?.saveData);
    window.addEventListener("online", network, {signal});
    window.addEventListener("offline", network, {signal});
    connection?.addEventListener("change", network, {signal});
    network();

    (async () => {
        try {
            const battery = await navigator.getBattery();
            if (signal.aborted) return;
            const update = () => send("battery", battery.level, battery.charging);
            battery.addEventListener("levelchange", update, {signal});
            battery.addEventListener("chargingchange", update, {signal});
            update();
        } catch { send("battery", null, false); }
    })();

    let asked = false, timeout;
    async function firstImport() {
        if (asked || signal.aborted) return;
        asked = true;
        timeout = setTimeout(() => send("persist", false), 10000);
        try { send("persist", await navigator.storage.persist() === true); }
        catch { send("persist", false); }
        finally { clearTimeout(timeout); }
    }
    port.onmessage = event => { if (event.data === "import") firstImport(); };
    return {
        firstImport,
        dispose() {
            listeners.abort();
            clearTimeout(timeout);
            port.onmessage = null;
            port.close();
        }
    };
}
"#)]
extern "C" {
    type Observers;
    #[wasm_bindgen(catch)]
    fn observe(port: &MessagePort) -> Result<Observers, JsValue>;
    #[wasm_bindgen(method, structural, js_name = firstImport)]
    fn first_import(this: &Observers);
    #[wasm_bindgen(method, structural)]
    fn dispose(this: &Observers);
}

/// Keep this on the page for as long as the engine worker lives.
pub struct PageSide(Observers);

impl PageSide {
    pub fn new(port: MessagePort) -> Result<Self, CoreError> {
        observe(&port).map(Self).map_err(browser_error)
    }

    /// Call from the import gesture. Duplicate signals from the worker are harmless.
    pub fn first_import(&self) {
        self.0.first_import();
    }
}

impl Drop for PageSide {
    fn drop(&mut self) {
        self.0.dispose();
    }
}

#[derive(Clone)]
struct State {
    network: watch::Sender<Network>,
    battery: watch::Sender<Option<Battery>>,
    warnings: watch::Sender<Vec<SystemWarning>>,
}

fn publish<T: PartialEq>(sender: &watch::Sender<T>, value: T) {
    sender.send_if_modified(|previous| {
        if *previous == value {
            return false;
        }
        *previous = value;
        true
    });
}

impl State {
    fn receive(&self, values: Array) {
        let value = values.get(1);
        match values.get(0).as_string().as_deref() {
            Some("network") => {
                let network = if value.as_bool() == Some(false) {
                    Network::Offline
                } else if values.get(2).as_bool() == Some(true) {
                    Network::Metered
                } else {
                    Network::Unmetered
                };
                publish(&self.network, network);
            }
            Some("battery") => {
                let battery = value.as_f64().filter(|level| level.is_finite()).map(|level| Battery {
                    percent: (level.clamp(0.0, 1.0) * 100.0).round() as u8,
                    charging: values.get(2).as_bool() == Some(true),
                });
                publish(&self.battery, battery);
            }
            Some("persist") => {
                let warnings = if value.as_bool() == Some(true) {
                    Vec::new()
                } else {
                    vec![SystemWarning::StorageMayBeCleared]
                };
                publish(&self.warnings, warnings);
            }
            _ => {}
        }
    }
}

/// The worker end of the platform channel. Messages queue even while the worker starts.
pub struct WebPlatform {
    port: MessagePort,
    state: State,
    _listener: Closure<dyn FnMut(MessageEvent)>,
}

impl WebPlatform {
    pub fn new(port: MessagePort) -> Self {
        let state = State {
            network: watch::channel(Network::Unmetered).0,
            battery: watch::channel(None).0,
            warnings: watch::channel(Vec::new()).0,
        };
        let shared = state.clone();
        let listener = Closure::<dyn FnMut(MessageEvent)>::own_assert_unwind_safe(move |event: MessageEvent| {
            if let Ok(values) = event.data().dyn_into::<Array>() {
                shared.receive(values);
            }
        });
        port.set_onmessage(Some(listener.as_ref().unchecked_ref()));
        Self {
            port,
            state,
            _listener: listener,
        }
    }

    /// For an import started by the engine instead of a page gesture.
    pub fn first_import(&self) -> Result<(), CoreError> {
        self.port.post_message(&"import".into()).map_err(browser_error)
    }
}

impl Drop for WebPlatform {
    fn drop(&mut self) {
        self.port.set_onmessage(None);
        self.port.close();
    }
}

impl Platform for WebPlatform {
    fn dirs(&self) -> Dirs {
        Dirs {
            data: "data".into(),
            cache: "cache".into(),
            logs: "logs".into(),
        }
    }

    fn device_name(&self) -> String {
        "Browser".into()
    }

    fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::new(WebSecrets)
    }

    fn network(&self) -> watch::Receiver<Network> {
        self.state.network.subscribe()
    }

    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        self.state.battery.subscribe()
    }

    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        self.state.warnings.subscribe()
    }

    fn utc_offset_min(&self, at: UnixMs) -> i32 {
        -Date::new(&JsValue::from_f64(at as f64)).get_timezone_offset() as i32
    }

    fn read_chosen<'a>(&'a self, _path: &'a str, _max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        Box::pin(async {
            Err(CoreError::new(
                ErrorCode::Unsupported,
                "the browser supplies chosen files as bytes",
            ))
        })
    }
}
