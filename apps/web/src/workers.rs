//! Worker entry points. The engine never waits on a decode or a render.

use std::sync::Arc;

use au_audio::output_web::{AudioWorker, WebBackend};
use au_bridge::EngineSide;
use au_contracts::error::ErrorCode;
use au_contracts::ids::SourceId;
use au_contracts::rt::Runtime;
use au_engine::compose::web::{Web, audio_sources, web};
use au_platform::web::{WebPlatform, WebRuntime};
use wasm_bindgen::prelude::*;
use web_sys::MessagePort;

use crate::bridge::{Port, Receiver};

#[wasm_bindgen]
pub struct Library {
    app: Web,
    _link: Receiver,
}

#[wasm_bindgen]
impl Library {
    pub fn focused(&self) {
        self.app.focused();
    }

    pub fn reconnected(&self, source: i64) {
        self.app.reconnected(SourceId(source));
    }

    pub async fn shutdown(&self) {
        self.app.engine.shutdown().await;
    }
}

#[wasm_bindgen]
pub async fn library(
    screen: MessagePort,
    platform: MessagePort,
    commands: MessagePort,
    local_files: bool,
) -> Result<Library, JsValue> {
    #[cfg(feature = "japanese")]
    let reading = crate::readings::optional();
    #[cfg(not(feature = "japanese"))]
    let reading = None;
    let app = web(
        WebPlatform::new(platform),
        WebBackend::new(commands),
        local_files,
        reading,
    )
    .await
    .map_err(|error| {
        JsValue::from_str(if error.code == ErrorCode::Conflict {
            "busy"
        } else {
            "storage"
        })
    })?;
    let engine = EngineSide::new(app.engine.clone(), Arc::new(Port(screen.clone())), Arc::new(WebRuntime));
    let link = Receiver::new(screen.clone(), move |bytes| engine.receive(bytes));
    // All initial slice publishers start in microtasks. Send a fence on the same ordered
    // port, so the first route uses restored library counts, even for an empty library.
    WebRuntime.sleep_ms(0).await;
    screen.post_message(&"restored".into())?;
    Ok(Library { app, _link: link })
}

#[wasm_bindgen]
pub struct Decoder {
    _audio: AudioWorker,
}

#[wasm_bindgen]
pub fn decoder(commands: MessagePort, page: MessagePort, feed: MessagePort, rate: u32, local_files: bool) -> Decoder {
    Decoder {
        _audio: AudioWorker::new(
            Arc::new(WebRuntime),
            audio_sources(local_files),
            commands,
            page,
            feed,
            rate,
        ),
    }
}
