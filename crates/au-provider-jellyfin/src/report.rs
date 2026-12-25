//! Playback reports to the server.
//!
//! Jellyfin 10.11 raises `PlayCount` in three places: `POST /Sessions/Playing` on every start,
//! `POST /Sessions/Playing/Stopped` only when `PositionTicks` is missing, and `UserPlayedItems`
//! (`BaseItem.MarkPlayed`) when `datePlayed` is supplied. The app decides when a play counts, so only
//! `ReportState::Scrobble` calls `UserPlayedItems` with `datePlayed`; start, progress, pause and stop only update
//! the session and never change `PlayCount`.

use std::collections::BTreeMap;

use au_contracts::error::CoreError;
use au_contracts::ids::UnixMs;
use au_contracts::provider::{PlaybackReport, ReportState};
use au_net::http::Method;

use crate::JellyfinProvider;
use crate::dto::{PlaybackProgressRequest, PlaybackStopRequest};
use crate::invalid;
use crate::time::{cursor_from_ms, ms_to_ticks};

#[derive(Default)]
pub(crate) struct Sessions {
    next: u64,
    active: BTreeMap<String, String>,
}

impl Sessions {
    fn new_id(&mut self, at: UnixMs) -> String {
        self.next = self.next.wrapping_add(1);
        format!("aurestia-{at}-{}", self.next)
    }

    fn start(&mut self, item: &str, at: UnixMs) -> String {
        let id = self.new_id(at);
        self.active.insert(item.to_owned(), id.clone());
        id
    }

    fn current(&mut self, item: &str, at: UnixMs) -> String {
        if let Some(id) = self.active.get(item) {
            return id.clone();
        }
        let id = self.new_id(at);
        self.active.insert(item.to_owned(), id.clone());
        id
    }

    fn stop(&mut self, item: &str, at: UnixMs) -> String {
        self.active.remove(item).unwrap_or_else(|| self.new_id(at))
    }
}

pub(crate) async fn report(provider: &JellyfinProvider, event: &PlaybackReport) -> Result<(), CoreError> {
    let item = event.item.trim();
    if item.is_empty() {
        return Err(invalid(provider.id, "empty Jellyfin item"));
    }
    let now = provider.rt.unix_ms();
    match event.state {
        ReportState::Scrobble => scrobble(provider, item, event).await,
        ReportState::Started => {
            let session = provider.report.lock().await.start(item, now);
            progress(provider, item, event, &session, false).await
        }
        ReportState::Progress => {
            let session = provider.report.lock().await.current(item, now);
            progress(provider, item, event, &session, false).await
        }
        ReportState::Paused => {
            let session = provider.report.lock().await.current(item, now);
            progress(provider, item, event, &session, true).await
        }
        ReportState::Stopped => {
            let session = provider.report.lock().await.stop(item, now);
            stopped(provider, item, event, &session).await
        }
        _ => Ok(()),
    }
}

/// Start is reported as progress rather than `/Sessions/Playing`, because the latter raises `PlayCount`.
async fn progress(
    provider: &JellyfinProvider,
    item: &str,
    event: &PlaybackReport,
    session: &str,
    paused: bool,
) -> Result<(), CoreError> {
    let auth = provider.auth_info().await?;
    let url = provider.url_for(&["Sessions", "Playing", "Progress"])?;
    let body = PlaybackProgressRequest {
        item_id: item,
        play_session_id: session,
        position_ticks: ms_to_ticks(event.position_ms),
        is_paused: paused,
        play_method: "DirectPlay",
    };
    let _ = provider.post_json(url, &auth.token, &body).await?;
    Ok(())
}

/// `PositionTicks` is always sent; Jellyfin adds a play when it is missing on stop.
async fn stopped(
    provider: &JellyfinProvider,
    item: &str,
    event: &PlaybackReport,
    session: &str,
) -> Result<(), CoreError> {
    let auth = provider.auth_info().await?;
    let url = provider.url_for(&["Sessions", "Playing", "Stopped"])?;
    let body = PlaybackStopRequest {
        item_id: item,
        play_session_id: session,
        position_ticks: ms_to_ticks(event.position_ms),
    };
    let _ = provider.post_json(url, &auth.token, &body).await?;
    Ok(())
}

/// Counts exactly one play, with the original start time, also when reported later for an offline listen.
async fn scrobble(provider: &JellyfinProvider, item: &str, event: &PlaybackReport) -> Result<(), CoreError> {
    let date = cursor_from_ms(event.started_at).ok_or_else(|| invalid(provider.id, "invalid Jellyfin play time"))?;
    let auth = provider.auth_info().await?;
    let mut url = provider.url_for(&["UserPlayedItems", item])?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("userId", &auth.user_id);
        pairs.append_pair("datePlayed", &date);
    }
    provider.send_no_body(Method::Post, url, &auth.token).await
}
