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
    let song_count = limit.to_string();
    let reply = provider
        .api_json(
            "search3",
            &[
                ("query", query),
                ("artistCount", "0"),
                ("albumCount", "0"),
                ("songCount", song_count.as_str()),
                ("songOffset", "0"),
            ],
        )
        .await?;
    let songs = reply
        .search_result3
        .map(|result| result.song)
        .unwrap_or_default();
    let take = usize::try_from(limit).unwrap_or(usize::MAX);
    let mut tracks = Vec::new();
    for song in songs.iter().take(take) {
        if song.id.is_empty() {
            continue;
        }
        provider.remember_song(song);
        tracks.push(map_track(None, song));
    }
    Ok(tracks)
}
