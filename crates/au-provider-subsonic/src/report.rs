//! Playback reports to the server.

use au_contracts::error::CoreError;
use au_contracts::provider::{PlaybackReport, ReportState};

use crate::SubsonicProvider;

pub(crate) async fn report(provider: &SubsonicProvider, event: &PlaybackReport) -> Result<(), CoreError> {
    provider.ensure_extensions().await;
    let (extensions, _) = provider.extensions_snapshot();
    if extensions.playback_report
        && let Some(state) = report_state(event.state)
    {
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
                ],
            )
            .await?;
        return Ok(());
    }
    scrobble(provider, event).await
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

async fn scrobble(provider: &SubsonicProvider, event: &PlaybackReport) -> Result<(), CoreError> {
    let time = event.started_at.to_string();
    provider
        .call_json(
            "scrobble",
            &[
                ("id", event.item.as_str()),
                ("time", time.as_str()),
                ("submission", "false"),
            ],
        )
        .await?;
    provider
        .call_json(
            "scrobble",
            &[
                ("id", event.item.as_str()),
                ("time", time.as_str()),
                ("submission", "true"),
            ],
        )
        .await?;
    Ok(())
}
