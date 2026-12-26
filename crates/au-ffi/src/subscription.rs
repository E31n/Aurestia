//! Each Kotlin flow owns a watch cursor. It never queues serialized copies.
use au_contracts::engine::EngineApi;
use au_contracts::rt::BoxFut;
use std::sync::Arc;
use tokio::sync::{Mutex, watch};

use crate::{BridgeError, invalid};

#[derive(uniffi::Object)]
pub struct Subscription {
    initial: String,
    next: Box<dyn Fn() -> BoxFut<'static, Result<Option<String>, BridgeError>> + Send + Sync>,
}

#[uniffi::export]
impl Subscription {
    pub fn initial(&self) -> String {
        self.initial.clone()
    }
    pub async fn changed(&self) -> Result<Option<String>, BridgeError> {
        (self.next)().await
    }
}

fn watch_json<T: Send + Sync + 'static>(
    mut rx: watch::Receiver<Arc<T>>,
    encode: fn(&T) -> serde_json::Result<String>,
) -> Result<Arc<Subscription>, BridgeError> {
    let first = rx.borrow_and_update().clone();
    let rx = Arc::new(Mutex::new(rx));
    Ok(Arc::new(Subscription {
        initial: encode(&first)?,
        next: Box::new(move || {
            let rx = rx.clone();
            Box::pin(async move {
                let mut cursor = rx.lock().await;
                if cursor.changed().await.is_err() {
                    return Ok(None);
                }
                let current = cursor.borrow_and_update().clone();
                drop(cursor);
                Ok(Some(encode(&current)?))
            })
        }),
    }))
}

pub fn subscribe(
    engine: &dyn EngineApi,
    topic: &str,
    instance: Option<&str>,
) -> Result<Arc<Subscription>, BridgeError> {
    macro_rules! slices {
        ($($field:ident),+) => {
            match topic {
                $(stringify!($field) => watch_json(engine.slices().$field.clone(), serde_json::to_string),)+
                "frame" => watch_json(engine.frame(instance.ok_or_else(invalid)?), serde_json::to_string),
                _ => Err(invalid()),
            }
        };
    }
    slices!(
        playback, queue, library, sources, lyrics, theme, home, widgets, downloads, settings, connect, sound, system
    )
}
