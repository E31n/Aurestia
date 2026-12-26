//! The only objects shared with the other realm are transferable ArrayBuffers.

use au_bridge::Link;
use js_sys::{Array, Uint8Array};
use wasm_bindgen::prelude::*;
use web_sys::{MessageEvent, MessagePort};

pub struct Port(pub MessagePort);

impl Link for Port {
    fn send(&self, message: Vec<u8>) {
        let bytes = Uint8Array::from(message.as_slice());
        if self
            .0
            .post_message_with_transferable(&bytes, &Array::of1(&bytes.buffer()))
            .is_err()
        {
            tracing::error!("the player connection closed");
        }
    }
}

pub struct Receiver {
    port: MessagePort,
    _listener: Closure<dyn FnMut(MessageEvent)>,
}

impl Receiver {
    pub fn new(port: MessagePort, mut receive: impl FnMut(&[u8]) + 'static) -> Self {
        let listener = Closure::<dyn FnMut(MessageEvent)>::own_assert_unwind_safe(move |event: MessageEvent| {
            if let Ok(bytes) = event.data().dyn_into::<Uint8Array>() {
                receive(&bytes.to_vec());
            }
        });
        port.set_onmessage(Some(listener.as_ref().unchecked_ref()));
        Self {
            port,
            _listener: listener,
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.port.set_onmessage(None);
        self.port.close();
    }
}
