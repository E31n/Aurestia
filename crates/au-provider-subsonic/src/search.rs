//! Live search.

use au_contracts::error::CoreError;
use au_contracts::provider::RemoteTrack;

use crate::SubsonicProvider;
use crate::mapping::map_track;

pub(crate) async fn search(
    provider: &SubsonicProvider,
    query: &str,
    limit: u32,
) -> Result<Vec<RemoteTrack>, CoreError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    provider.ensure_extensions().await;
    let take = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut tracks = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for folder in provider.folders().await? {
        let reply = provider.songs(folder, query, limit, 0).await?;
        let songs = reply.search_result3.map(|result| result.song).unwrap_or_default();
        for song in songs {
            if song.id.is_empty() || (folder.is_some() && !seen.insert(song.id.clone())) {
                continue;
            }
            provider.remember_song(&song);
            tracks.push(map_track(None, &song));
            if tracks.len() == take {
                return Ok(tracks);
            }
        }
    }
    Ok(tracks)
}
