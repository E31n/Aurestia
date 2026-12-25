//! Rich presence over Discord's local IPC only. Dropping the task also drops its session.

mod pipe;

use std::io;
use std::sync::Arc;

use au_contracts::engine::{EngineApi, PlayStatus, PlaybackSlice, SettingsSlice};
use au_contracts::rt::{Runtime, TaskHandle};
use serde_json::{Value, json};

const INTERVAL: u64 = 15_000;

/// The application id is used only for the handshake. Never serialize a Track into a Discord message.
pub fn activity(settings: &SettingsSlice, playback: &PlaybackSlice) -> Option<(String, Value)> {
    if !settings.discord_presence() || settings.privacy_offline_only() || playback.status != PlayStatus::Playing {
        return None;
    }
    let id = settings.ui::<String>("discord.application_id")?;
    if !id.bytes().all(|b| b.is_ascii_digit()) || id.parse::<u64>().ok()? == 0 {
        return None;
    }
    let track = playback.track.as_ref()?;
    let artist = track
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let limit = |text: &str| text.chars().take(128).collect::<String>();
    Some((id, json!({"details": limit(&track.title), "state": limit(&artist)})))
}

pub(super) fn start(engine: &dyn EngineApi, rt: Arc<dyn Runtime>) -> TaskHandle {
    start_with::<pipe::Session>(engine, rt)
}

/// A local connection. Dropping one clears its activity, including when the task is cancelled.
pub trait Connection: Sized + Send + 'static {
    fn open(id: &str) -> impl Future<Output = io::Result<Self>> + Send;
    fn publish(&mut self, activity: &Value) -> impl Future<Output = io::Result<()>> + Send;
    fn disconnected(&mut self) -> impl Future<Output = ()> + Send;
}

pub fn start_with<C: Connection>(engine: &dyn EngineApi, rt: Arc<dyn Runtime>) -> TaskHandle {
    let mut settings = engine.slices().settings.clone();
    let mut playback = engine.slices().playback.clone();
    let clock = rt.clone();
    rt.spawn(
        "discord",
        Box::pin(async move {
            let mut connection: Option<C> = None;
            let mut published: Option<(String, Value)> = None;
            let mut next = 0_u64;
            loop {
                let wanted = activity(&settings.borrow_and_update(), &playback.borrow_and_update());
                if wanted.is_none() || published.as_ref().map(|(id, _)| id) != wanted.as_ref().map(|(id, _)| id) {
                    connection = None;
                    published = None;
                }
                let pending = wanted != published;
                let delay = next.saturating_sub(clock.mono_ms());
                if pending
                    && delay == 0
                    && let Some((id, data)) = &wanted
                {
                    let send = async {
                        if connection.is_none() {
                            connection = Some(C::open(id).await?);
                        }
                        if let Some(session) = &mut connection {
                            session.publish(data).await?;
                        }
                        Ok::<_, std::io::Error>(())
                    };
                    let sent = tokio::select! {
                        biased;
                        result = settings.changed() => {
                            if result.is_err() { break; }
                            connection = None;
                            published = None;
                            continue;
                        }
                        result = playback.changed() => {
                            if result.is_err() { break; }
                            connection = None;
                            published = None;
                            continue;
                        }
                        result = send => result.is_ok(),
                        _ = clock.sleep_ms(1_000) => false,
                    };
                    next = clock.mono_ms().saturating_add(INTERVAL);
                    if sent {
                        published = wanted;
                    } else {
                        connection = None;
                        published = None;
                    }
                    continue;
                }
                tokio::select! {
                    result = settings.changed() => if result.is_err() { break; },
                    result = playback.changed() => if result.is_err() { break; },
                    _ = clock.sleep_ms(delay), if pending => {},
                    _ = async {
                        match &mut connection {
                            Some(session) => session.disconnected().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        connection = None;
                        published = None;
                    }
                }
            }
        }),
    )
}
