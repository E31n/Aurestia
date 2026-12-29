//! The lists from the library that a widget asks for in `data`.

use std::cmp::Ordering;

use au_contracts::engine::{
    AlbumFilter, AlbumPage, AlbumSort, AlbumSortKey, ArtistPage, Bookmark, MixCard, PlayTarget, Query, QueryResult,
    RecentItem, RecentKind, SearchHits, SmartRules, TrackFilter, TrackPage, TrackSort, TrackSortKey,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{AlbumId, ArtistId, PlaylistId, SourceId};
use au_contracts::model::{Album, Artist, Playlist, Track};
use au_contracts::rt::BoxFut;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use super::AppData;
use super::time::local_day;

/// A list never shows more entries than this, whatever `limit` says.
pub const MAX_LIST_LIMIT: u32 = 50;
/// The keys of an item of a list, as far as they make sense for it.
pub const ITEM_FIELDS: &[&str] = &[
    "id", "title", "name", "artist", "album", "cover", "count", "duration", "track", "reason", "covers", "at",
];
/// The filters a list accepts.
pub const LIST_FILTERS: &[&str] = &[
    "playlist", "album", "artist", "genre", "source", "liked", "text", "rules",
];

const MAX_QUERY_LIMIT: u32 = 500;

/// Where a list comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataFrom {
    #[default]
    Tracks,
    Albums,
    Artists,
    Playlists,
    Recent,
    Mixes,
    Bookmarks,
    Search,
}

impl DataFrom {
    pub const ALL: &[DataFrom] = &[
        DataFrom::Tracks,
        DataFrom::Albums,
        DataFrom::Artists,
        DataFrom::Playlists,
        DataFrom::Recent,
        DataFrom::Mixes,
        DataFrom::Bookmarks,
        DataFrom::Search,
    ];
}

/// A sort order of a list. Text is A to Z; dates, counts, ratings, lengths and years are biggest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataSort {
    Title,
    Artist,
    Album,
    Added,
    LastPlayed,
    PlayCount,
    Duration,
    Rating,
    Year,
    Random,
}

impl DataSort {
    pub const ALL: &[DataSort] = &[
        DataSort::Title,
        DataSort::Artist,
        DataSort::Album,
        DataSort::Added,
        DataSort::LastPlayed,
        DataSort::PlayCount,
        DataSort::Duration,
        DataSort::Rating,
        DataSort::Year,
        DataSort::Random,
    ];

    fn descending(self) -> bool {
        !matches!(
            self,
            DataSort::Title | DataSort::Artist | DataSort::Album | DataSort::Random
        )
    }
}

/// A pick from the list. `daily` chooses the same random entry all local day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DataPick {
    Daily,
}

impl DataPick {
    pub const ALL: &[DataPick] = &[DataPick::Daily];
}

/// An id as a setting stores it: the number itself, its decimal text, or an object with `id` and its name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum IdRef {
    Number(i64),
    Text(String),
    Named { id: i64 },
}

impl IdRef {
    pub fn id(&self) -> Option<i64> {
        match self {
            IdRef::Number(id) | IdRef::Named { id } => Some(*id),
            IdRef::Text(text) => text.trim().parse::<i64>().ok(),
        }
    }
}

/// One list of a widget's `data` object, with its values filled in.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataSpec {
    #[serde(default)]
    pub from: DataFrom,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub playlist: Option<IdRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub album: Option<IdRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<IdRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub genre: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<IdRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub liked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<SmartRules>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sort: Option<DataSort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pick: Option<DataPick>,
    #[serde(default, deserialize_with = "de_limit", skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl DataSpec {
    /// The play target of a resolved `list` argument of `queue.play` and its siblings. Only a sorted list of tracks
    /// maps to one; anything else is played by the ids the host has for it.
    pub fn play_target(&self) -> Option<PlayTarget> {
        if !matches!(self.from, DataFrom::Tracks)
            || self.text.as_deref().is_some_and(|text| !text.trim().is_empty())
            || self.pick.is_some()
        {
            return None;
        }
        let playlist = self.playlist.as_ref().and_then(IdRef::id);
        if let Some(id) = playlist
            && self.album.is_none()
            && self.artist.is_none()
            && self.genre.is_none()
            && self.source.is_none()
            && self.liked != Some(true)
            && self.rules.is_none()
        {
            return Some(PlayTarget::Playlist(PlaylistId(id)));
        }
        if self.playlist.is_some() {
            return None;
        }
        let filter = track_filter(self)?;
        let sort = match self.sort {
            None => TrackSort::default(),
            Some(sort) => {
                let (by, descending) = track_sort_key(sort)?;
                TrackSort { by, descending }
            }
        };
        Some(PlayTarget::List { filter, sort })
    }
}

fn de_limit<'de, D>(deserializer: D) -> Result<Option<u32>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|n| n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= f64::from(u32::MAX))
            .map(|n| Some(n as u32))
            .ok_or_else(|| D::Error::custom("limit must be a whole number")),
        Some(Value::String(text)) => text
            .trim()
            .parse::<u32>()
            .map(Some)
            .map_err(|_| D::Error::custom("limit must be a whole number")),
        Some(_) => Err(D::Error::custom("limit must be a whole number")),
    }
}

/// The entries of one list, from the library and sorted and cut as the spec says.
///
/// The query starts as soon as this is called, so the future can live on its own.
pub fn list(spec: &DataSpec, app: &dyn AppData) -> BoxFut<'static, Result<Vec<Value>, CoreError>> {
    let limit = spec.limit.unwrap_or(MAX_LIST_LIMIT).clamp(1, MAX_LIST_LIMIT);
    let fetch = if spec.sort.is_some() || spec.pick.is_some() {
        MAX_QUERY_LIMIT
    } else {
        limit
    };
    let (query, answer) = match build_query(spec, app, fetch) {
        Ok(built) => built,
        Err(error) => return Box::pin(std::future::ready(Err(error))),
    };
    let response = app.query(query);
    let spec = spec.clone();
    let now = app.unix_ms();
    let offset = app.utc_offset_min(now);
    Box::pin(async move {
        let result = response.await?;
        let mut items = decode(answer, result)?;
        for (index, item) in items.iter_mut().enumerate() {
            item.order = index;
        }
        finish_items(&mut items, &spec, limit, now, offset);
        Ok(items.into_iter().map(|item| item.value).collect())
    })
}

#[derive(Clone, Copy)]
enum Answer {
    Tracks,
    Albums,
    Artists,
    Playlists,
    SearchTracks,
    SearchAlbums,
    SearchArtists,
    SearchPlaylists,
    Recent,
    Mixes,
    Bookmarks,
}

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

fn wrong_answer() -> CoreError {
    CoreError::new(ErrorCode::Internal, "the library answered something else")
}

fn build_query(spec: &DataSpec, app: &dyn AppData, fetch: u32) -> Result<(Query, Answer), CoreError> {
    let fetch = fetch.clamp(1, MAX_QUERY_LIMIT);
    let search = spec.text.as_deref().map(str::trim).filter(|text| !text.is_empty());
    match spec.from {
        DataFrom::Tracks => tracks_query(spec, app, fetch, search),
        DataFrom::Albums => albums_query(spec, app, fetch, search),
        DataFrom::Artists => artists_query(spec, fetch, search),
        DataFrom::Playlists => playlists_query(spec, fetch, search),
        DataFrom::Search => {
            if has_other_filters(spec) {
                return Err(invalid("a search list takes no other filters"));
            }
            let text = search.ok_or_else(|| invalid("a search list needs text"))?;
            Ok((
                Query::Search {
                    text: text.to_string(),
                    limit: fetch,
                },
                Answer::SearchTracks,
            ))
        }
        DataFrom::Recent => {
            if any_filter(&DataSpec {
                liked: None,
                ..spec.clone()
            }) {
                return Err(invalid("recent songs only accept a liked filter"));
            }
            Ok((
                Query::Recent {
                    what: if spec.liked == Some(true) {
                        RecentKind::Liked
                    } else {
                        RecentKind::Played
                    },
                    limit: fetch,
                },
                Answer::Recent,
            ))
        }
        DataFrom::Mixes => {
            if any_filter(spec) {
                return Err(invalid("mixes take no filters"));
            }
            Ok((Query::Mixes, Answer::Mixes))
        }
        DataFrom::Bookmarks => {
            if any_filter(spec) {
                return Err(invalid("bookmarks take no filters"));
            }
            Ok((Query::Bookmarks { track: None }, Answer::Bookmarks))
        }
    }
}

fn tracks_query(
    spec: &DataSpec,
    app: &dyn AppData,
    fetch: u32,
    search: Option<&str>,
) -> Result<(Query, Answer), CoreError> {
    let playlist = id_of(spec.playlist.as_ref(), "playlist")?;
    let album = id_of(spec.album.as_ref(), "album")?;
    let artist = id_of(spec.artist.as_ref(), "artist")?;
    let source = spec
        .source
        .as_ref()
        .map(|reference| source_of(reference, app).ok_or_else(|| invalid("source")))
        .transpose()?;
    let liked = spec.liked == Some(true);
    let genre = spec.genre.is_some();
    let rules = spec.rules.is_some();
    let others = u8::from(album.is_some())
        + u8::from(artist.is_some())
        + u8::from(source.is_some())
        + u8::from(liked)
        + u8::from(genre)
        + u8::from(rules);
    if let Some(text) = search {
        if playlist.is_some() || others > 0 {
            return Err(invalid("text cannot be combined with other filters"));
        }
        return Ok((
            Query::Search {
                text: text.to_string(),
                limit: fetch,
            },
            Answer::SearchTracks,
        ));
    }
    if let Some(playlist) = playlist {
        if others > 0 {
            return Err(invalid("a playlist cannot be combined with other filters"));
        }
        return Ok((
            Query::PlaylistItems {
                id: PlaylistId(playlist),
                offset: 0,
                limit: fetch,
            },
            Answer::Tracks,
        ));
    }
    if others > 1 {
        return Err(invalid("choose one filter"));
    }
    let filter = if let Some(id) = album {
        TrackFilter::Album(AlbumId(id))
    } else if let Some(id) = artist {
        TrackFilter::Artist(ArtistId(id))
    } else if let Some(genre) = &spec.genre {
        TrackFilter::Genre(genre.clone())
    } else if let Some(id) = source {
        TrackFilter::Source(id)
    } else if liked {
        TrackFilter::Liked
    } else if let Some(rules) = &spec.rules {
        TrackFilter::Rules(rules.clone())
    } else {
        TrackFilter::All
    };
    Ok((
        Query::Tracks {
            filter,
            sort: query_track_sort(spec.sort),
            offset: 0,
            limit: fetch,
        },
        Answer::Tracks,
    ))
}

fn albums_query(
    spec: &DataSpec,
    app: &dyn AppData,
    fetch: u32,
    search: Option<&str>,
) -> Result<(Query, Answer), CoreError> {
    if spec.playlist.is_some() || spec.album.is_some() || spec.liked == Some(true) || spec.rules.is_some() {
        return Err(invalid("albums take artist, genre and source filters"));
    }
    let artist = id_of(spec.artist.as_ref(), "artist")?;
    let source = spec
        .source
        .as_ref()
        .map(|reference| source_of(reference, app).ok_or_else(|| invalid("source")))
        .transpose()?;
    let genre = spec.genre.is_some();
    let others = u8::from(artist.is_some()) + u8::from(source.is_some()) + u8::from(genre);
    if let Some(text) = search {
        if others > 0 {
            return Err(invalid("text cannot be combined with other filters"));
        }
        return Ok((
            Query::Search {
                text: text.to_string(),
                limit: fetch,
            },
            Answer::SearchAlbums,
        ));
    }
    if others > 1 {
        return Err(invalid("choose one filter"));
    }
    let filter = if let Some(id) = artist {
        AlbumFilter::Artist(ArtistId(id))
    } else if let Some(genre) = &spec.genre {
        AlbumFilter::Genre(genre.clone())
    } else if let Some(id) = source {
        AlbumFilter::Source(id)
    } else {
        AlbumFilter::All
    };
    Ok((
        Query::Albums {
            filter,
            sort: query_album_sort(spec.sort),
            offset: 0,
            limit: fetch,
        },
        Answer::Albums,
    ))
}

fn artists_query(spec: &DataSpec, fetch: u32, search: Option<&str>) -> Result<(Query, Answer), CoreError> {
    if has_other_filters(spec) {
        return Err(invalid("artists take no filters"));
    }
    if let Some(text) = search {
        return Ok((
            Query::Search {
                text: text.to_string(),
                limit: fetch,
            },
            Answer::SearchArtists,
        ));
    }
    Ok((
        Query::Artists {
            offset: 0,
            limit: fetch,
        },
        Answer::Artists,
    ))
}

fn playlists_query(spec: &DataSpec, fetch: u32, search: Option<&str>) -> Result<(Query, Answer), CoreError> {
    if has_other_filters(spec) {
        return Err(invalid("playlists take no filters"));
    }
    if let Some(text) = search {
        return Ok((
            Query::Search {
                text: text.to_string(),
                limit: fetch,
            },
            Answer::SearchPlaylists,
        ));
    }
    Ok((Query::Playlists, Answer::Playlists))
}

fn any_filter(spec: &DataSpec) -> bool {
    has_other_filters(spec) || spec.text.as_deref().is_some_and(|text| !text.trim().is_empty())
}

fn has_other_filters(spec: &DataSpec) -> bool {
    spec.playlist.is_some()
        || spec.album.is_some()
        || spec.artist.is_some()
        || spec.genre.is_some()
        || spec.source.is_some()
        || spec.liked == Some(true)
        || spec.rules.is_some()
}

fn id_of(reference: Option<&IdRef>, what: &'static str) -> Result<Option<i64>, CoreError> {
    match reference {
        None => Ok(None),
        Some(reference) => reference.id().map(Some).ok_or_else(|| invalid(what)),
    }
}

fn source_of(reference: &IdRef, app: &dyn AppData) -> Option<SourceId> {
    match reference {
        IdRef::Number(id) | IdRef::Named { id } => Some(SourceId(*id)),
        IdRef::Text(text) => text
            .trim()
            .parse::<i64>()
            .ok()
            .map(SourceId)
            .or_else(|| super::source_by_name(text.trim(), app)),
    }
}

fn track_filter(spec: &DataSpec) -> Option<TrackFilter> {
    let liked = spec.liked == Some(true);
    let present = u8::from(spec.album.is_some())
        + u8::from(spec.artist.is_some())
        + u8::from(spec.genre.is_some())
        + u8::from(spec.source.is_some())
        + u8::from(liked)
        + u8::from(spec.rules.is_some());
    if present > 1 {
        return None;
    }
    if let Some(album) = &spec.album {
        return Some(TrackFilter::Album(AlbumId(album.id()?)));
    }
    if let Some(artist) = &spec.artist {
        return Some(TrackFilter::Artist(ArtistId(artist.id()?)));
    }
    if let Some(genre) = &spec.genre {
        return Some(TrackFilter::Genre(genre.clone()));
    }
    if let Some(source) = &spec.source {
        return Some(TrackFilter::Source(SourceId(source.id()?)));
    }
    if liked {
        return Some(TrackFilter::Liked);
    }
    if let Some(rules) = &spec.rules {
        return Some(TrackFilter::Rules(rules.clone()));
    }
    Some(TrackFilter::All)
}

fn query_track_sort(sort: Option<DataSort>) -> TrackSort {
    let Some(sort) = sort else {
        return TrackSort::default();
    };
    match track_sort_key(sort) {
        Some((by, descending)) => TrackSort { by, descending },
        None => TrackSort::default(),
    }
}

fn track_sort_key(sort: DataSort) -> Option<(TrackSortKey, bool)> {
    Some(match sort {
        DataSort::Title => (TrackSortKey::Title, false),
        DataSort::Artist => (TrackSortKey::Artist, false),
        DataSort::Album => (TrackSortKey::Album, false),
        DataSort::Added => (TrackSortKey::Added, true),
        DataSort::LastPlayed => (TrackSortKey::LastPlayed, true),
        DataSort::PlayCount => (TrackSortKey::PlayCount, true),
        DataSort::Duration => (TrackSortKey::Duration, true),
        DataSort::Rating => (TrackSortKey::Rating, true),
        DataSort::Year | DataSort::Random => return None,
    })
}

fn query_album_sort(sort: Option<DataSort>) -> AlbumSort {
    let Some(sort) = sort else {
        return AlbumSort::default();
    };
    match sort {
        DataSort::Title => AlbumSort {
            by: AlbumSortKey::Title,
            descending: false,
        },
        DataSort::Artist => AlbumSort {
            by: AlbumSortKey::Artist,
            descending: false,
        },
        DataSort::Year => AlbumSort {
            by: AlbumSortKey::Year,
            descending: true,
        },
        DataSort::Added => AlbumSort {
            by: AlbumSortKey::Added,
            descending: true,
        },
        _ => AlbumSort::default(),
    }
}

fn decode(answer: Answer, result: QueryResult) -> Result<Vec<Item>, CoreError> {
    Ok(match (answer, result) {
        (Answer::Tracks, QueryResult::Tracks(page)) => from_track_page(page),
        (Answer::Albums, QueryResult::Albums(page)) => from_album_page(page),
        (Answer::Artists, QueryResult::Artists(page)) => from_artist_page(page),
        (Answer::Playlists, QueryResult::Playlists(items)) => items.iter().map(item_from_playlist).collect(),
        (Answer::SearchTracks, QueryResult::Search(hits)) => from_search(hits, "tracks"),
        (Answer::SearchAlbums, QueryResult::Search(hits)) => from_search(hits, "albums"),
        (Answer::SearchArtists, QueryResult::Search(hits)) => from_search(hits, "artists"),
        (Answer::SearchPlaylists, QueryResult::Search(hits)) => from_search(hits, "playlists"),
        (Answer::Recent, QueryResult::Recent(items)) => items.iter().map(item_from_recent).collect(),
        (Answer::Mixes, QueryResult::Mixes(items)) => items.iter().map(item_from_mix).collect(),
        (Answer::Bookmarks, QueryResult::Bookmarks(items)) => items.iter().map(item_from_bookmark).collect(),
        _ => return Err(wrong_answer()),
    })
}

fn from_track_page(page: TrackPage) -> Vec<Item> {
    page.items.iter().map(item_from_track).collect()
}

fn from_album_page(page: AlbumPage) -> Vec<Item> {
    page.items.iter().map(item_from_album).collect()
}

fn from_artist_page(page: ArtistPage) -> Vec<Item> {
    page.items.iter().map(item_from_artist).collect()
}

fn from_search(hits: SearchHits, of: &str) -> Vec<Item> {
    match of {
        "albums" => hits.albums.iter().map(item_from_album).collect(),
        "artists" => hits.artists.iter().map(item_from_artist).collect(),
        "playlists" => hits.playlists.iter().map(item_from_playlist).collect(),
        _ => hits.tracks.iter().map(item_from_track).collect(),
    }
}

fn join_artists(track: &Track) -> String {
    track
        .artists
        .iter()
        .map(|artist| artist.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

fn item_from_track(track: &Track) -> Item {
    let artist = join_artists(track);
    let album = track
        .album
        .as_ref()
        .map(|album| album.title.clone())
        .unwrap_or_default();
    Item {
        value: json!({
            "id": track.id.0,
            "title": track.title,
            "name": track.title,
            "artist": artist,
            "album": album,
            "cover": track.cover.map(|cover| cover.0),
            "duration": f64::from(track.duration_ms) / 1000.0,
            "track": track.id.0,
        }),
        order: 0,
        title: track.title.clone(),
        artist,
        album,
        added: track.state.added_at,
        last_played: track.state.last_played_at.unwrap_or(0),
        play_count: track.state.play_count,
        duration_ms: track.duration_ms,
        rating: track.state.rating.unwrap_or(0),
        year: i64::from(track.year.unwrap_or(0)),
    }
}

fn item_from_album(album: &Album) -> Item {
    let artist = album
        .artist
        .as_ref()
        .map(|artist| artist.name.clone())
        .unwrap_or_default();
    Item {
        value: json!({
            "id": album.id.0,
            "title": album.title,
            "name": album.title,
            "artist": artist,
            "album": album.title,
            "cover": album.cover.map(|cover| cover.0),
            "count": album.track_count,
            "duration": album.duration_ms as f64 / 1000.0,
        }),
        order: 0,
        title: album.title.clone(),
        artist,
        album: album.title.clone(),
        added: album.added_at,
        last_played: 0,
        play_count: 0,
        duration_ms: u32::try_from(album.duration_ms).unwrap_or(u32::MAX),
        rating: 0,
        year: i64::from(album.year.unwrap_or(0)),
    }
}

fn item_from_artist(artist: &Artist) -> Item {
    Item {
        value: json!({
            "id": artist.id.0,
            "title": artist.name,
            "name": artist.name,
            "artist": artist.name,
            "cover": artist.cover.map(|cover| cover.0),
            "count": artist.track_count,
        }),
        order: 0,
        title: artist.name.clone(),
        artist: artist.name.clone(),
        album: String::new(),
        added: 0,
        last_played: 0,
        play_count: 0,
        duration_ms: 0,
        rating: 0,
        year: 0,
    }
}

fn item_from_playlist(playlist: &Playlist) -> Item {
    Item {
        value: json!({
            "id": playlist.id.0,
            "title": playlist.name,
            "name": playlist.name,
            "cover": playlist.cover.map(|cover| cover.0),
            "count": playlist.track_count,
            "duration": playlist.duration_ms as f64 / 1000.0,
        }),
        order: 0,
        title: playlist.name.clone(),
        artist: String::new(),
        album: String::new(),
        added: playlist.updated_at,
        last_played: playlist.updated_at,
        play_count: 0,
        duration_ms: u32::try_from(playlist.duration_ms).unwrap_or(u32::MAX),
        rating: 0,
        year: 0,
    }
}

fn item_from_recent(recent: &RecentItem) -> Item {
    let mut item = match (&recent.track, &recent.album) {
        (Some(track), _) => item_from_track(track),
        (None, Some(album)) => item_from_album(album),
        (None, None) => Item {
            value: json!({"id": 0, "title": "", "name": ""}),
            order: 0,
            title: String::new(),
            artist: String::new(),
            album: String::new(),
            added: recent.at,
            last_played: recent.at,
            play_count: 0,
            duration_ms: 0,
            rating: 0,
            year: 0,
        },
    };
    item.added = recent.at;
    item.last_played = recent.at;
    item
}

fn item_from_mix(mix: &MixCard) -> Item {
    use au_contracts::engine::MixKind;
    let (key, name, track) = match mix.kind {
        MixKind::SongRadio { seed } => (format!("songRadio:{}", seed.0), "Song radio".to_string(), Some(seed.0)),
        MixKind::VibeRadio { seed } => (format!("vibeRadio:{}", seed.0), "Vibe radio".to_string(), Some(seed.0)),
        MixKind::ForgottenFavorites => (
            "forgottenFavorites".to_string(),
            "Forgotten favorites".to_string(),
            None,
        ),
        MixKind::RecentlyAdded => ("recentlyAdded".to_string(), "Recently added".to_string(), None),
        MixKind::OnThisDay => ("onThisDay".to_string(), "On this day".to_string(), None),
        MixKind::ForYou => ("forYou".to_string(), "For you".to_string(), None),
        MixKind::MostPlayed => ("mostPlayed".to_string(), "Most played".to_string(), None),
        _ => ("mix".to_string(), "Mix".to_string(), None),
    };
    let because = mix.because.as_deref().unwrap_or_default();
    let reason = match mix.kind {
        MixKind::SongRadio { .. } | MixKind::VibeRadio { .. } if !because.is_empty() => {
            format!("Because you like {because}")
        }
        MixKind::ForgottenFavorites => "Loved once, not heard for a while".to_string(),
        MixKind::RecentlyAdded => "New in your library".to_string(),
        MixKind::OnThisDay => "What you played around this day".to_string(),
        MixKind::ForYou => "A daily selection from your library".to_string(),
        MixKind::MostPlayed => "What you come back to".to_string(),
        _ => String::new(),
    };
    let mut value = json!({
        "id": key,
        "title": name,
        "name": name,
        "reason": reason,
        "cover": mix.covers.first().map(|cover| cover.0),
        "covers": mix.covers.iter().map(|cover| cover.0).collect::<Vec<_>>(),
        "count": mix.count,
    });
    if let Some(track) = track {
        value["track"] = json!(track);
    }
    Item {
        value,
        order: 0,
        title: name,
        artist: String::new(),
        album: String::new(),
        added: 0,
        last_played: 0,
        play_count: mix.count,
        duration_ms: 0,
        rating: 0,
        year: 0,
    }
}

fn item_from_bookmark(bookmark: &Bookmark) -> Item {
    let title = if bookmark.label.is_empty() {
        bookmark.note.clone()
    } else {
        bookmark.label.clone()
    };
    let value = json!({
        "id": bookmark.id.0,
        "title": title,
        "name": title,
        "track": bookmark.track.0,
        "at": f64::from(bookmark.start_ms) / 1000.0,
        "duration": bookmark
            .end_ms
            .map(|end_ms| f64::from(end_ms.saturating_sub(bookmark.start_ms)) / 1000.0),
    });
    Item {
        value,
        order: 0,
        title,
        artist: String::new(),
        album: String::new(),
        added: bookmark.created_at,
        last_played: bookmark.created_at,
        play_count: 0,
        duration_ms: bookmark
            .end_ms
            .map_or(0, |end_ms| end_ms.saturating_sub(bookmark.start_ms)),
        rating: 0,
        year: 0,
    }
}

struct Item {
    value: Value,
    order: usize,
    title: String,
    artist: String,
    album: String,
    added: i64,
    last_played: i64,
    play_count: u32,
    duration_ms: u32,
    rating: u8,
    year: i64,
}

fn finish_items(items: &mut Vec<Item>, spec: &DataSpec, limit: u32, now: i64, offset: i32) {
    if let Some(sort) = spec.sort {
        if matches!(sort, DataSort::Random) {
            shuffle_items(items, day_seed(now, offset));
        } else {
            sort_items(items, sort);
        }
    }
    if spec.pick == Some(DataPick::Daily) {
        if !items.is_empty() {
            let index = (day_seed(now, offset) % items.len() as u64) as usize;
            let chosen = items.swap_remove(index);
            items.clear();
            items.push(chosen);
        }
        return;
    }
    items.truncate(limit as usize);
}

fn sort_items(items: &mut [Item], sort: DataSort) {
    let descending = sort.descending();
    items.sort_by(|a, b| {
        let order = match sort {
            DataSort::Title => compare_text(&a.title, &b.title),
            DataSort::Artist => compare_text(&a.artist, &b.artist),
            DataSort::Album => compare_text(&a.album, &b.album),
            DataSort::Added => a.added.cmp(&b.added),
            DataSort::LastPlayed => a.last_played.cmp(&b.last_played),
            DataSort::PlayCount => a.play_count.cmp(&b.play_count),
            DataSort::Duration => a.duration_ms.cmp(&b.duration_ms),
            DataSort::Rating => a.rating.cmp(&b.rating),
            DataSort::Year => a.year.cmp(&b.year),
            DataSort::Random => Ordering::Equal,
        };
        let order = if descending { order.reverse() } else { order };
        order.then(a.order.cmp(&b.order))
    });
}

fn compare_text(a: &str, b: &str) -> Ordering {
    a.chars()
        .flat_map(char::to_lowercase)
        .cmp(b.chars().flat_map(char::to_lowercase))
}

fn day_seed(now: i64, offset: i32) -> u64 {
    let day = local_day(now, offset);
    splitmix64((day as u64) ^ 0x6A09_E667_F3BC_C909)
}

fn shuffle_items(items: &mut [Item], seed: u64) {
    let mut state = seed;
    for index in (1..items.len()).rev() {
        state = splitmix64(state);
        let other = (state % (index as u64 + 1)) as usize;
        items.swap(index, other);
    }
}

fn splitmix64(mut state: u64) -> u64 {
    state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
}
