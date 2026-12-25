//! Tracks similar to one on the server. Jellyfin sends no similarity score, so it is `0.0`.

use std::collections::BTreeSet;

use au_contracts::error::CoreError;
use au_contracts::provider::SimilarItem;

use crate::JellyfinProvider;
use crate::dto::ItemsResult;
use crate::invalid;

pub(crate) async fn similar(
    provider: &JellyfinProvider,
    item: &str,
    limit: u32,
) -> Result<Vec<SimilarItem>, CoreError> {
    let id = provider.id;
    let item = item.trim();
    if item.is_empty() {
        return Err(invalid(id, "empty Jellyfin item"));
    }
    if limit == 0 {
        return Ok(Vec::new());
    }
    let auth = provider.auth_info().await?;
    let mut url = provider.url_for(&["Items", item, "Similar"])?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("userId", &auth.user_id);
        pairs.append_pair("limit", &limit.to_string());
    }
    let page: ItemsResult = provider.get_json(url, Some(&auth.token)).await?;
    let take = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut out = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in page.items {
        let Some(item_id) = entry
            .id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        if seen.insert(item_id.to_owned()) {
            out.push(SimilarItem {
                item: item_id.to_owned(),
                score: 0.0,
            });
            if out.len() >= take {
                break;
            }
        }
    }
    Ok(out)
}
