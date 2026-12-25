//! Playback reports to the server.

use au_contracts::error::CoreError;
use au_contracts::provider::{PlaybackReport, ReportState};

use crate::SubsonicProvider;

/// The app decides when a play counts and says so with `Scrobble`. Whatever else a server hears must not count,
/// or one listen would show up several times.
pub(crate) async fn report(provider: &SubsonicProvider, event: &PlaybackReport) -> Result<(), CoreError> {
    provider.ensure_extensions().await;
    let (extensions, _) = provider.extensions_snapshot();
    match (event.state, report_state(event.state)) {
        (ReportState::Scrobble, _) => scrobble(provider, event, true).await,
        (_, Some(state)) if extensions.playback_report => timeline(provider, event, state).await,
        (ReportState::Started, _) => scrobble(provider, event, false).await,
        _ => Ok(()),
    }
}

async fn timeline(provider: &SubsonicProvider, event: &PlaybackReport, state: &str) -> Result<(), CoreError> {
    let position = event.position_ms.to_string();
    let rate = playback_rate(event.rate).to_string();
    provider
        .call_json(
            "reportPlayback",
            &[
                ("mediaId", event.item.as_str()),
                ("mediaType", "song"),
                ("positionMs", position.as_str()),
                ("state", state),
                ("playbackRate", rate.as_str()),
                ("ignoreScrobble", "true"),
            ],
        )
        .await?;
    Ok(())
}

fn report_state(state: ReportState) -> Option<&'static str> {
    match state {
        ReportState::Started => Some("starting"),
        ReportState::Progress => Some("playing"),
        ReportState::Paused => Some("paused"),
        ReportState::Stopped => Some("stopped"),
        _ => None,
    }
}

fn playback_rate(rate: f32) -> f32 {
    if rate.is_finite() && rate > 0.0 { rate } else { 1.0 }
}

/// `counts` is false for "now playing".
async fn scrobble(provider: &SubsonicProvider, event: &PlaybackReport, counts: bool) -> Result<(), CoreError> {
    let time = event.started_at.to_string();
    provider
        .call_json(
            "scrobble",
            &[
                ("id", event.item.as_str()),
                ("time", time.as_str()),
                ("submission", if counts { "true" } else { "false" }),
            ],
        )
        .await?;
    Ok(())
}
