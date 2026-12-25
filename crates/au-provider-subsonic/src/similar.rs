//! Songs similar to one on the server.

use au_contracts::error::CoreError;
use au_contracts::provider::SimilarItem;

use crate::SubsonicProvider;

pub(crate) async fn similar(
    provider: &SubsonicProvider,
    item: &str,
    limit: u32,
) -> Result<Vec<SimilarItem>, CoreError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    provider.ensure_extensions().await;
    let (extensions, _) = provider.extensions_snapshot();
    let count = limit.to_string();
    let take = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut out = Vec::new();
    if extensions.sonic_similarity {
        let reply = provider
            .call_json("getSonicSimilarTracks", &[("id", item), ("count", count.as_str())])
            .await?;
        for matched in reply.sonic_match {
            let Some(song) = matched.entry else {
                continue;
            };
            if song.id.is_empty() {
                continue;
            }
            provider.remember_song(&song);
            out.push(SimilarItem {
                item: song.id,
                score: matched.similarity.unwrap_or(0.0),
            });
        }
    } else {
        let reply = provider
            .call_json("getSimilarSongs2", &[("id", item), ("count", count.as_str())])
            .await?;
        let songs = reply.similar_songs2.map(|songs| songs.song).unwrap_or_default();
        for song in songs {
            if song.id.is_empty() {
                continue;
            }
            provider.remember_song(&song);
            out.push(SimilarItem {
                item: song.id,
                score: 0.0,
            });
        }
    }
    out.truncate(take);
    Ok(out)
}
