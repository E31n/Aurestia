//! What the search page holds and draws.

use au_contracts::engine::{LiveHit, LyricHit, SearchHits};
use au_contracts::error::CoreError;
use au_contracts::ids::{AlbumId, ArtistId, PlaylistId, SourceId, TrackId};
use au_contracts::model::{Album, Artist, Playlist, Track};
use au_contracts::provider::SourceKind;
use gpui_kit::{ElementId, SharedString};

use super::filter::Filter;

/// What a result is, and what choosing it does.
#[derive(Clone)]
pub(super) enum ItemKind {
    Track(Box<Track>),
    Album(Box<Album>),
    Artist(Box<Artist>),
    Playlist(Box<Playlist>),
    Lyric(Box<LyricHit>),
    Live { source: SourceId, hit: Box<LiveHit> },
}

/// The identity of a row across answers. A new answer keeps the selection on the same result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ItemKey {
    Track(TrackId),
    Album(AlbumId),
    Artist(ArtistId),
    Playlist(PlaylistId),
    Lyric {
        track: TrackId,
        index: usize,
    },
    Live {
        source: SourceId,
        index: usize,
    },
    /// The row at the end of a part that was cut.
    ShowAll(Filter),
}

impl ItemKey {
    pub(super) fn element_id(&self) -> ElementId {
        match self {
            Self::Track(id) => track_id(*id),
            Self::Album(id) => album_id(*id),
            Self::Artist(id) => artist_id(*id),
            Self::Playlist(id) => playlist_id(*id),
            Self::Lyric { track, index } => lyric_id(*track, *index),
            Self::Live { source, index } => live_id(*source, *index),
            Self::ShowAll(part) => part.show_all_id(),
        }
    }

    pub(super) fn like_id(&self) -> Option<ElementId> {
        match self {
            Self::Track(id) => Some(track_like_id(*id)),
            Self::Lyric { track, index } => Some(lyric_like_id(*track, *index)),
            Self::Live { source, index } => Some(live_like_id(*source, *index)),
            Self::Album(_) | Self::Artist(_) | Self::Playlist(_) | Self::ShowAll(_) => None,
        }
    }

    /// Of the play button on the cover.
    pub(super) fn play_id(&self) -> Option<ElementId> {
        let id = match self {
            Self::Track(id) => ("search-play-track", id.0 as u64),
            Self::Album(id) => ("search-play-album", id.0 as u64),
            Self::Artist(id) => ("search-play-artist", id.0 as u64),
            Self::Playlist(id) => ("search-play-playlist", id.0 as u64),
            Self::Lyric { track, index } => ("search-play-lyric", packed(track.0, *index as u32)),
            Self::Live { source, index } => ("search-play-live", packed(source.0, *index as u32)),
            Self::ShowAll(_) => return None,
        };
        Some(id.into())
    }
}

#[derive(Clone)]
pub(super) struct SearchItem {
    pub(super) key: ItemKey,
    pub(super) query: SharedString,
    pub(super) kind: ItemKind,
}

pub(super) enum Row {
    Header(SharedString),
    Note {
        text: SharedString,
        error: bool,
    },
    Item(SearchItem),
    ShowAll {
        key: ItemKey,
        count: usize,
    },
    /// Holds the place of a result. The first one of a part says what is being waited for.
    Skeleton(Option<SharedString>),
}

impl Row {
    pub(super) fn key(&self) -> Option<&ItemKey> {
        match self {
            Self::Item(item) => Some(&item.key),
            Self::ShowAll { key, .. } => Some(key),
            _ => None,
        }
    }
}

pub(super) fn find_item<'a>(rows: &'a [Row], key: &ItemKey) -> Option<&'a SearchItem> {
    rows.iter().find_map(|row| match row {
        Row::Item(item) if &item.key == key => Some(item),
        _ => None,
    })
}

pub(super) fn hits_empty(hits: &SearchHits) -> bool {
    hits.tracks.is_empty()
        && hits.albums.is_empty()
        && hits.artists.is_empty()
        && hits.playlists.is_empty()
        && hits.lyrics.is_empty()
}

pub(super) fn packed(high: i64, low: u32) -> u64 {
    ((high as u64) << 32) | u64::from(low)
}

pub(super) fn track_id(id: TrackId) -> ElementId {
    ("search-track", id.0 as u64).into()
}

pub(super) fn track_like_id(id: TrackId) -> ElementId {
    ("search-like-track", id.0 as u64).into()
}

pub(super) fn album_id(id: AlbumId) -> ElementId {
    ("search-album", id.0 as u64).into()
}

pub(super) fn artist_id(id: ArtistId) -> ElementId {
    ("search-artist", id.0 as u64).into()
}

pub(super) fn playlist_id(id: PlaylistId) -> ElementId {
    ("search-playlist", id.0 as u64).into()
}

pub(super) fn lyric_id(track: TrackId, index: usize) -> ElementId {
    ("search-lyric", packed(track.0, index as u32)).into()
}

pub(super) fn lyric_like_id(track: TrackId, index: usize) -> ElementId {
    ("search-like-lyric", packed(track.0, index as u32)).into()
}

pub(super) fn live_id(source: SourceId, index: usize) -> ElementId {
    ("search-live", packed(source.0, index as u32)).into()
}

pub(super) fn live_like_id(source: SourceId, index: usize) -> ElementId {
    ("search-like-live", packed(source.0, index as u32)).into()
}

#[derive(Default)]
pub(super) struct LibraryState {
    /// The last answer, with the text it answered.
    pub(super) hits: Option<Hits>,
    pub(super) error: Option<CoreError>,
    pub(super) loading: bool,
}

pub(super) struct Hits {
    pub(super) text: String,
    pub(super) hits: SearchHits,
}

pub(super) struct LiveSection {
    pub(super) source: SourceId,
    pub(super) name: String,
    pub(super) kind: SourceKind,
    /// The last answer, with the text it answered.
    pub(super) hits: Option<LiveHits>,
    pub(super) error: Option<CoreError>,
    pub(super) loading: bool,
}

pub(super) struct LiveHits {
    pub(super) text: String,
    pub(super) hits: Vec<LiveHit>,
}

pub(super) struct PendingSeek {
    pub(super) track: TrackId,
    pub(super) ms: u32,
    /// The play the engine was on before the line was chosen. The line seeks once another play has begun.
    pub(super) after_play: u64,
}
