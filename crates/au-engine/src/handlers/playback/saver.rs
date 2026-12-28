//! Playback only. Keep the library identity and never promote a substitute
//! stream to an original file or use it to measure the original recording.
use std::sync::Arc;

use au_contracts::ids::SourceId;
use au_contracts::model::{Codec, Track};
use au_contracts::platform::Network;
use au_contracts::provider::{Providers, RemoteTrack, StreamRequest, StreamSource};
use au_library::matching::normalize_title;

use crate::spine::EngineCx;

fn provider(cx: &EngineCx) -> Option<SourceId> {
    let settings = cx.slices.settings.get();
    if !settings.data_saver() || settings.privacy_offline_only() || cx.slices.system.get().network == Network::Offline {
        return None;
    }
    cx.slices.sources.get().youtube_music()
}

fn name(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn matching<'a>(track: &Track, results: &'a [RemoteTrack]) -> Option<&'a str> {
    let title = normalize_title(&track.title);
    let artist = name(&track.artists.first()?.name);
    if artist.is_empty() || title.base.is_empty() || track.duration_ms == 0 {
        return None;
    }
    // Allow whole-second timestamps and small differences in silence at either end.
    let tolerance = (track.duration_ms / 50).clamp(1_000, 4_000);
    results
        .iter()
        .filter(|hit| {
            !hit.item.is_empty()
                && hit.duration_ms > 0
                && hit.duration_ms.abs_diff(track.duration_ms) <= tolerance
                && normalize_title(&hit.title) == title
                && hit.artists.iter().any(|candidate| name(candidate) == artist)
        })
        .min_by_key(|hit| hit.duration_ms.abs_diff(track.duration_ms))
        .map(|hit| hit.item.as_str())
}

pub(super) async fn resolve(cx: &EngineCx, track: &Track) -> Option<StreamSource> {
    let id = provider(cx)?;
    let plugin = cx.providers.get(id)?;
    let artist = track.artists.first()?.name.trim();
    if artist.is_empty() || track.title.trim().is_empty() || track.duration_ms == 0 {
        return None;
    }
    let query = format!("{} {artist}", track.title.trim());
    let current = || provider(cx) == Some(id) && cx.providers.get(id).is_some_and(|p| Arc::ptr_eq(&plugin, &p));
    let lookup = async {
        let hits = plugin.search(&query, 10).await.ok()?;
        let item = matching(track, &hits)?;
        if !current() {
            return None;
        }
        let request = StreamRequest {
            max_kbps: Some(64),
            accept: vec![Codec::Opus, Codec::Aac],
            start_ms: 0,
        };
        let stream = plugin.resolve(item, &request).await.ok()?;
        (current() && matches!(stream, StreamSource::Http { .. })).then_some(stream)
    };
    tokio::select! {
        answer = lookup => answer,
        () = cx.rt.sleep_ms(8_000) => None,
    }
}
