//! Server portraits can take much longer to fetch than the track list. Keep
//! this work outside the sync planner, including cache maintenance.
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{CoverId, SourceId};
use au_contracts::provider::{Providers, SourceKind};
use au_net::images::Covers;
use au_store::media::MediaRepo;
use std::collections::BTreeMap;
use tokio::sync::Mutex;

use crate::query::covers::covers;
use crate::spine::EngineCx;

#[derive(Default)]
struct Pictures(Mutex<()>);

pub(super) fn after_scan(cx: &EngineCx, source: SourceId) {
    let owner = cx.clone();
    cx.spawn(async move {
        let cx = owner;
        let lane = cx.state::<Pictures>();
        let _guard = lane.0.lock().await;
        let Ok(db) = cx.db() else { return };
        let repo = MediaRepo::new(db.clone());
        let Ok(cache) = covers(&cx) else { return };
        if let Ok(mut stop) = cx.source_work(source) {
            tokio::select! {
                biased;
                _ = stop.changed() => return,
                result = refresh(&cx,source,&repo,&cache) => {
                    if let Err(e) = result {tracing::debug!(code=?e.code,"artist pictures unavailable");}
                }
            }
        }
        if let Ok(Some((highest, live))) = repo.cover_usage().await {
            cache.prune(highest, &live).await;
        }
    })
    .detach();
}

async fn refresh(cx: &EngineCx, source: SourceId, repo: &MediaRepo, cache: &Covers) -> Result<(), CoreError> {
    let Some(provider) = cx.providers.get(source) else {
        return Ok(());
    };
    if !matches!(provider.kind(), SourceKind::Subsonic | SourceKind::Jellyfin)
        || cx.slices.settings.get().privacy_offline_only()
    {
        return Ok(());
    }
    let credits = repo.artist_credits(source).await?;
    if credits.is_empty() {
        return Ok(());
    }
    let directory = provider.artist_pictures().await?;
    let mut known: BTreeMap<&str, Option<CoverId>> = BTreeMap::new();
    let mut updates = Vec::new();
    for (artist, name) in credits {
        if cx.slices.settings.get().privacy_offline_only() {
            return Ok(());
        }
        let mut photos = Vec::new();
        let mut retry = false;
        for key in picture_keys(&name, &directory) {
            let photo = if let Some(hit) = known.get(key) {
                *hit
            } else {
                let id = repo.ensure_cover(source, &format!("\0portrait:{key}")).await?;
                // A server can publish a key that resolves to a generic silhouette.
                let photo = match cache.original(id).await {
                    Ok(_) => Some(id),
                    Err(e) if e.code == ErrorCode::NotFound => None,
                    Err(_) => {
                        retry = true;
                        break;
                    }
                };
                known.insert(key, photo);
                photo
            };
            if let Some(id) = photo {
                photos.push(id);
            }
            if photos.len() == 4 {
                break;
            }
        }
        if retry {
            continue;
        }
        let cover = match photos.as_slice() {
            [] => None,
            [one] => Some(*one),
            _ => Some(repo.artist_collage(source, &photos).await?),
        };
        updates.push((artist, cover));
        if updates.len() == 64 && repo.set_artist_pictures(source, std::mem::take(&mut updates)).await? {
            cx.slices.library.update(|s| s.revision += 1);
        }
    }
    if !updates.is_empty() && repo.set_artist_pictures(source, updates).await? {
        cx.slices.library.update(|s| s.revision += 1);
    }
    Ok(())
}

fn picture_keys<'a>(name: &str, pictures: &'a BTreeMap<String, String>) -> Vec<&'a str> {
    let name = name.trim().to_lowercase();
    // Honour an actual group name containing punctuation before splitting a credit.
    if let Some(key) = pictures.get(&name) {
        return vec![key];
    }
    let mut keys = Vec::new();
    for part in name.split(',').flat_map(|credit| credit.split(" & ")) {
        if let Some(key) = pictures.get(part.trim())
            && !keys.contains(&key.as_str())
        {
            keys.push(key.as_str());
        }
    }
    keys
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn joint_credits_keep_order_and_skip_missing_and_duplicate_pictures() {
        let mut pictures = BTreeMap::from([("a".into(), "one".into()), ("b".into(), "two".into())]);
        assert_eq!(picture_keys("A, B & C", &pictures), ["one", "two"]);
        assert_eq!(picture_keys("A, A & C", &pictures), ["one"]);
        assert!(picture_keys("D & E", &pictures).is_empty());
        pictures.insert("a & b".into(), "group".into());
        assert_eq!(picture_keys("A & B", &pictures), ["group"]);
    }
}
