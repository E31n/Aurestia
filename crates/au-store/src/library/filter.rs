//! WHERE clauses and ORDER BY keys for the four main lists.

use au_contracts::engine::{AlbumFilter, AlbumSort, AlbumSortKey, TrackFilter, TrackSort, TrackSortKey};
use au_contracts::error::{CoreError, ErrorCode};
use rusqlite::types::Value;

pub(super) struct FilterSql {
    pub(super) clause: String,
    pub(super) params: Vec<Value>,
}

fn unsupported(what: &str) -> CoreError {
    CoreError::new(
        ErrorCode::Unsupported,
        format!("{what} is not supported by this repository"),
    )
}

pub(super) fn track_filter(filter: &TrackFilter) -> Result<FilterSql, CoreError> {
    let mut params = Vec::new();
    let clause = match filter {
        TrackFilter::All => "t.hidden = 0".to_owned(),
        TrackFilter::Liked => "t.hidden = 0 AND t.liked = 1".to_owned(),
        TrackFilter::Album(album) => {
            params.push(Value::Integer(album.0));
            "+t.hidden = 0 AND t.id IN (SELECT v.track_id FROM track_versions v \
             JOIN sources s ON s.id = v.source_id AND s.enabled WHERE v.album_id = ?)"
                .to_owned()
        }
        TrackFilter::Artist(artist) => {
            params.push(Value::Integer(artist.0));
            "+t.hidden = 0 AND t.id IN (SELECT track_id FROM track_artists WHERE artist_id = ?)".to_owned()
        }
        TrackFilter::Genre(genre) => {
            params.push(Value::Text(genre.clone()));
            "+t.hidden = 0 AND t.id IN (SELECT tg.track_id FROM genres g JOIN track_genres tg ON tg.genre_id = g.id \
             WHERE g.name = ? COLLATE NOCASE)"
                .to_owned()
        }
        TrackFilter::Source(source) => {
            params.push(Value::Integer(source.0));
            "t.hidden = 0 AND EXISTS(SELECT 1 FROM track_versions v \
             JOIN sources s ON s.id = v.source_id AND s.enabled \
             WHERE v.track_id = t.id AND v.source_id = ?)"
                .to_owned()
        }
        TrackFilter::Rules(_) => return Err(unsupported("smart rules")),
        _ => return Err(unsupported("this track filter")),
    };
    Ok(FilterSql { clause, params })
}

/// Joins from a version `v` to its source and its song, if both may be shown.
///
/// The `+` keeps SQLite from starting with every song that is not hidden. It has no statistics here and takes "not
/// hidden" for a rare value, which made counting artists take seconds. So wherever a song is reached by its id, its
/// `hidden` gets the `+`.
const SHOWN: &str = "JOIN sources s ON s.id = v.source_id AND s.enabled \
    JOIN tracks t ON t.id = v.track_id AND +t.hidden = 0";

pub(super) const ALBUM_VISIBLE: &str = "EXISTS(SELECT 1 FROM track_versions v \
    JOIN sources s ON s.id = v.source_id AND s.enabled \
    JOIN tracks t ON t.id = v.track_id AND +t.hidden = 0 \
    WHERE v.album_id = a.id)";

pub(super) fn album_filter(filter: &AlbumFilter) -> Result<FilterSql, CoreError> {
    let mut params = Vec::new();
    let clause = match filter {
        AlbumFilter::All => ALBUM_VISIBLE.to_owned(),
        AlbumFilter::Artist(artist) => {
            params.push(Value::Integer(artist.0));
            params.push(Value::Integer(artist.0));
            format!(
                "{ALBUM_VISIBLE} AND a.id IN (SELECT id FROM albums WHERE artist_id = ? \
                 UNION SELECT v.album_id FROM track_artists ta JOIN track_versions v ON v.track_id = ta.track_id {SHOWN} \
                 WHERE ta.artist_id = ?)"
            )
        }
        AlbumFilter::Genre(genre) => {
            params.push(Value::Text(genre.clone()));
            format!(
                "a.id IN (SELECT v.album_id FROM genres g JOIN track_genres tg ON tg.genre_id = g.id \
                 JOIN track_versions v ON v.track_id = tg.track_id {SHOWN} WHERE g.name = ? COLLATE NOCASE)"
            )
        }
        AlbumFilter::Compilations => format!("a.compilation = 1 AND {ALBUM_VISIBLE}"),
        AlbumFilter::Source(source) => {
            params.push(Value::Integer(source.0));
            // A source has thousands of versions, an album a dozen.
            format!("EXISTS(SELECT 1 FROM track_versions v {SHOWN} WHERE v.album_id = a.id AND +v.source_id = ?)")
        }
        _ => return Err(unsupported("this album filter")),
    };
    Ok(FilterSql { clause, params })
}

pub(super) fn track_order(sort: TrackSort) -> String {
    let column = match sort.by {
        TrackSortKey::Artist => "artist_sort",
        TrackSortKey::Album => "album_sort",
        TrackSortKey::Added => "added_at",
        TrackSortKey::LastPlayed => "last_played_at",
        TrackSortKey::PlayCount => "play_count",
        TrackSortKey::Duration => "duration_ms",
        TrackSortKey::Rating => "rating",
        _ => "sort_title",
    };
    let direction = if sort.descending { "DESC" } else { "ASC" };
    format!("t.{column} {direction}, t.id {direction}")
}

pub(super) fn album_order(sort: AlbumSort) -> String {
    let column = match sort.by {
        AlbumSortKey::Artist => "artist_sort",
        AlbumSortKey::Year => "year",
        AlbumSortKey::Added => "added_at",
        _ => "sort_title",
    };
    let direction = if sort.descending { "DESC" } else { "ASC" };
    format!("a.{column} {direction}, a.id {direction}")
}
