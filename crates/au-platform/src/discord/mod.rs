//! Rich presence over Discord's local IPC only. Dropping the task also drops its session.

mod pipe;
mod timeline;

use std::io;
use std::sync::Arc;

use au_contracts::engine::{EngineApi, PlayStatus, PlaybackSlice, SettingKey, SettingsSlice};
use au_contracts::ids::TrackId;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use serde_json::{Value, json};
use timeline::Timeline;

const INTERVAL: u64 = 15_000;
const COVER_TIMEOUT_MS: u64 = 10_000;
const COVER_GRACE_MS: u64 = 250;
const MAX_COVER_URL_LEN: usize = 256;
const MAX_ASSET_KEY_LEN: usize = 128;
const DEFAULT_APPLICATION_ID: &str = "1586247275464630294";

/// Resolves a verified public HTTPS cover URL for a playing track. Never returns local or private server URLs.
pub trait CoverUrl: Send + Sync + 'static {
    fn cover_url(&self, track: TrackId) -> BoxFut<'_, Option<String>>;
}

/// Default resolver that never fetches online covers.
pub struct NoCovers;

impl CoverUrl for NoCovers {
    fn cover_url(&self, _: TrackId) -> BoxFut<'_, Option<String>> {
        Box::pin(async { None })
    }
}

/// Re-validates that a cover URL is a public HTTPS address safe to send over Discord IPC.
pub fn valid_cover_url(url: &str) -> Option<&str> {
    if url.is_empty() || url.len() > MAX_COVER_URL_LEN {
        return None;
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control() || c == '\\') {
        return None;
    }
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    let (host, port) = match authority.split_once(':') {
        None => (authority, None),
        Some((host, port)) => (host, Some(port)),
    };
    if let Some(port) = port
        && (port.is_empty()
            || !port.bytes().all(|b| b.is_ascii_digit())
            || port.parse::<u16>().ok().is_none_or(|n| n == 0))
    {
        return None;
    }
    if !is_public_hostname(host) {
        return None;
    }
    Some(url)
}

fn is_public_hostname(host: &str) -> bool {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() || host.starts_with('[') || host.parse::<std::net::Ipv4Addr>().is_ok() {
        return false;
    }
    let lower = host.to_ascii_lowercase();
    if !lower.contains('.')
        || lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".lan")
        || lower.ends_with(".home.arpa")
        || lower
            .rsplit('.')
            .next()
            .is_some_and(|tld| tld.bytes().all(|b| b.is_ascii_digit()))
    {
        return false;
    }
    lower.split('.').all(|part| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

/// Validates a Discord application Art Asset key (never a URL or path).
pub fn valid_asset_key(key: &str) -> Option<&str> {
    let key = key.trim();
    if key.is_empty() || key.len() > MAX_ASSET_KEY_LEN {
        return None;
    }
    if key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
        Some(key)
    } else {
        None
    }
}

pub(super) fn sanitize_activity(activity: &Value) -> Value {
    let mut clean = activity.clone();
    let drop_assets = if let Some(assets) = clean.get_mut("assets").and_then(Value::as_object_mut) {
        let keep = assets
            .get("large_image")
            .and_then(Value::as_str)
            .is_some_and(|value| valid_cover_url(value).is_some() || valid_asset_key(value).is_some());
        if !keep {
            assets.remove("large_image");
            assets.remove("large_text");
        }
        assets.is_empty()
    } else {
        false
    };
    if drop_assets && let Some(obj) = clean.as_object_mut() {
        obj.remove("assets");
    }
    clean
}

fn application_id(settings: &SettingsSlice) -> Option<&str> {
    let key = SettingKey::Ui("discord.application_id".into());
    // Reset stores the UI key's default value (null). A malformed override must fail closed.
    let id = match settings.values.get(&key) {
        None | Some(Value::Null) => return Some(DEFAULT_APPLICATION_ID),
        Some(value) => value.as_str()?.trim(),
    };
    if id.is_empty() {
        return Some(DEFAULT_APPLICATION_ID);
    }
    (id.bytes().all(|b| b.is_ascii_digit()) && id.parse::<u64>().is_ok_and(|n| n != 0)).then_some(id)
}

/// The application id is used only for the handshake. Never serialize a Track into a Discord message.
pub fn activity(settings: &SettingsSlice, playback: &PlaybackSlice) -> Option<(String, Value)> {
    activity_with_cover(settings, playback, None)
}

/// Builds a Discord `SET_ACTIVITY` payload with an optional verified public HTTPS cover URL,
/// falling back to `ui.discord.default_image` when set (or omitting `large_image` so Discord
/// shows the application's default logo).
pub fn activity_with_cover(
    settings: &SettingsSlice,
    playback: &PlaybackSlice,
    cover_url: Option<&str>,
) -> Option<(String, Value)> {
    if !settings.discord_presence() || settings.privacy_offline_only() || playback.status != PlayStatus::Playing {
        return None;
    }
    let id = application_id(settings)?;
    let track = playback.track.as_ref()?;
    let artist = track
        .artists
        .iter()
        .map(|a| a.name.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    let limit = |text: &str| text.chars().take(128).collect::<String>();
    // Discord RPC defaults to Playing. Type 2 selects Listening.
    let mut payload = json!({"type": 2, "details": limit(&track.title)});
    if !artist.trim().is_empty() {
        payload["state"] = json!(limit(&artist));
    }
    let default_image = settings.ui::<String>("discord.default_image");
    let large_image = cover_url
        .and_then(valid_cover_url)
        .or_else(|| default_image.as_deref().and_then(valid_asset_key));
    if let Some(image) = large_image {
        let label = track
            .album
            .as_ref()
            .map(|album| album.title.trim())
            .filter(|title| !title.is_empty())
            .unwrap_or(&track.title);
        let mut assets = json!({"large_image": image});
        let large_text = limit(label);
        if !large_text.is_empty() {
            assets["large_text"] = json!(large_text);
        }
        payload["assets"] = assets;
    }
    Some((id.to_owned(), payload))
}

pub(super) fn start_covers(engine: &dyn EngineApi, rt: Arc<dyn Runtime>, covers: impl CoverUrl) -> TaskHandle {
    start_with_covers::<pipe::Session>(engine, rt, covers)
}

/// A local connection. Dropping one clears its activity, including when the task is cancelled.
pub trait Connection: Sized + Send + 'static {
    fn open(id: &str) -> impl Future<Output = io::Result<Self>> + Send;
    fn publish(&mut self, activity: &Value) -> impl Future<Output = io::Result<()>> + Send;
    fn disconnected(&mut self) -> impl Future<Output = ()> + Send;
}

pub fn start_with<C: Connection>(engine: &dyn EngineApi, rt: Arc<dyn Runtime>) -> TaskHandle {
    start_with_covers::<C>(engine, rt, NoCovers)
}

pub fn start_with_covers<C: Connection>(
    engine: &dyn EngineApi,
    rt: Arc<dyn Runtime>,
    covers: impl CoverUrl,
) -> TaskHandle {
    let mut settings = engine.slices().settings.clone();
    let mut playback = engine.slices().playback.clone();
    let clock = rt.clone();
    rt.spawn(
        "discord",
        Box::pin(async move {
            let mut connection: Option<C> = None;
            let mut published: Option<(String, Value)> = None;
            let mut published_time = None;
            let mut resolved: Option<(TrackId, Option<String>)> = None;
            let mut deferred = None;
            let mut cover_context = None;
            let mut next = 0_u64;
            loop {
                let current_settings = settings.borrow_and_update().clone();
                let current_playback = playback.borrow_and_update().clone();
                let base = activity(&current_settings, &current_playback);
                let track_id = current_playback.track.as_ref().map(|track| track.id);
                // Position/buffer updates can be faster than a single IPC handshake.
                // Consume those ticks without dropping the in-flight request.
                let interrupted = |p: &Arc<PlaybackSlice>| {
                    p.status != PlayStatus::Playing || p.track.as_ref().map(|t| t.id) != track_id
                };
                if base.is_none() || published.as_ref().map(|(id, _)| id) != base.as_ref().map(|(id, _)| id) {
                    connection = None;
                    published = None;
                }
                // A track can gain art after playback starts. Retain a slow lookup
                // across unrelated settings updates, but discard it on pause or
                // when the artwork or permission to search changes.
                let context = base
                    .as_ref()
                    .and_then(|_| current_playback.track.as_ref())
                    .map(|track| (track.id, track.cover, current_settings.covers_online()));
                if context != cover_context {
                    cover_context = context;
                    resolved = None;
                    deferred = None;
                }
                let cached_cover = resolved
                    .as_ref()
                    .filter(|(tid, _)| Some(*tid) == track_id)
                    .and_then(|(_, url)| url.as_deref());
                let wanted = activity_with_cover(&current_settings, &current_playback, cached_cover);
                let needs_cover =
                    wanted.is_some() && track_id.is_some() && resolved.as_ref().map(|(tid, _)| *tid) != track_id;
                let timeline = Timeline::from_playback(&current_playback);
                let pending = wanted != published
                    || needs_cover
                    || (wanted.is_some() && Timeline::changed(published_time, timeline));
                let delay = next.saturating_sub(clock.mono_ms());
                if needs_cover
                    && delay == 0
                    && let Some(tid) = track_id
                {
                    // Use cached art immediately. Slow artwork must not hold up presence.
                    let mut request = covers.cover_url(tid);
                    let lookup = tokio::select! {
                        biased;
                        result = settings.changed() => {
                            if result.is_err() { break; }
                            continue;
                        }
                        result = playback.wait_for(interrupted) => {
                            if result.is_err() { break; }
                            continue;
                        }
                        url = &mut request => url,
                        _ = clock.sleep_ms(COVER_GRACE_MS) => {
                            deferred = Some((tid, request, clock.sleep_ms(COVER_TIMEOUT_MS - COVER_GRACE_MS)));
                            None
                        },
                    };
                    let safe = lookup.and_then(|url| valid_cover_url(&url).map(str::to_owned));
                    resolved = Some((tid, safe));
                    continue;
                }
                if pending
                    && delay == 0
                    && let Some((id, data)) = &wanted
                {
                    let send = async {
                        if connection.is_none() {
                            connection = Some(C::open(id).await?);
                        }
                        if let Some(session) = &mut connection {
                            // Keep the comparison payload independent of the wall clock.
                            let mut activity = data.clone();
                            if let Some(time) = timeline {
                                activity["timestamps"] = time.timestamps(clock.as_ref());
                            }
                            session.publish(&activity).await?;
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
                        result = playback.wait_for(|p| interrupted(p) || p.track != current_playback.track) => {
                            if result.is_err() { break; }
                            connection = None;
                            published = None;
                            continue;
                        }
                        result = send => {
                            if let Err(error) = &result {
                                tracing::warn!(kind = ?error.kind(), "Discord presence update failed");
                            }
                            result.is_ok()
                        },
                        _ = clock.sleep_ms(5_000) => {
                            tracing::warn!("Discord presence update timed out");
                            false
                        },
                    };
                    next = clock.mono_ms().saturating_add(INTERVAL);
                    if sent {
                        published = wanted;
                        published_time = timeline;
                    } else {
                        connection = None;
                        published = None;
                    }
                    continue;
                }
                tokio::select! {
                    biased;
                    result = settings.changed() => {
                        if result.is_err() { break; }
                    },
                    result = playback.wait_for(|p| {
                        p.status != current_playback.status || p.track != current_playback.track
                            || (wanted.is_some() && Timeline::changed(timeline, Timeline::from_playback(p)))
                    }) => if result.is_err() { break; },
                    (id, url) = async {
                        if let Some((id, request, deadline)) = &mut deferred {
                            let url = tokio::select! {
                                url = request => url,
                                _ = deadline => None,
                            };
                            (*id, url)
                        } else {
                            std::future::pending().await
                        }
                    } => {
                        deferred = None;
                        resolved = Some((id, url.and_then(|s| valid_cover_url(&s).map(str::to_owned))));
                    }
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
