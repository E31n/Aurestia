//! Live search in the user's music libraries.

use std::collections::BTreeSet;

use au_contracts::error::CoreError;
use au_contracts::provider::RemoteTrack;

use crate::JellyfinProvider;
use crate::client::ItemQuery;
use crate::map::map_track;

pub(crate) async fn search(
    provider: &JellyfinProvider,
    query: &str,
    limit: u32,
) -> Result<Vec<RemoteTrack>, CoreError> {
    let limit = limit.min(500);
    let query = query.trim();
    if limit == 0 || query.is_empty() {
        return Ok(Vec::new());
    }
    let max = usize::try_from(limit).unwrap_or(usize::MAX);
    let auth = provider.auth_info().await?;
    let views = provider.music_views(&auth).await?;
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for view in &views {
        if out.len() >= max {
            break;
        }
        let remaining = limit.saturating_sub(u32::try_from(out.len()).unwrap_or(u32::MAX));
        if remaining == 0 {
            break;
        }
        let view_id = view.id.as_deref().unwrap_or_default();
        let page = provider
            .items_page(
                &auth,
                &ItemQuery {
                    view: Some(view_id),
                    start: 0,
                    limit: remaining,
                    min_date_last_saved: None,
                    search: Some(query),
                    detailed: true,
                },
            )
            .await?;
        for track in page.items.iter().filter_map(map_track) {
            if seen.insert(track.item.clone()) {
                out.push(track);
                if out.len() >= max {
                    break;
                }
            }
        }
    }
    Ok(out)
}
