//! Each Kotlin flow owns a watch cursor. It never queues serialized copies.
use au_contracts::engine::EngineApi;
use au_contracts::rt::BoxFut;
use std::sync::Arc;
use tokio::sync::{Mutex, watch};

use crate::{BridgeError, invalid};

type Next = dyn Fn() -> BoxFut<'static, Result<Option<String>, BridgeError>> + Send + Sync;

#[derive(uniffi::Object)]
pub struct Subscription {
    initial: std::sync::Mutex<String>,
    next: Box<Next>,
}

#[uniffi::export]
impl Subscription {
    /// Consumed once before the change loop. Do not keep a second copy of a whole lobby.
    pub fn initial(&self) -> String {
        std::mem::take(&mut *self.initial.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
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
        initial: std::sync::Mutex::new(encode(&first)?),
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
