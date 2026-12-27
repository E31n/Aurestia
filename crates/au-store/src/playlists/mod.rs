//! Playlists and the cheap edits that keep their order.

mod artwork;
mod items;
mod meta;
mod ranks;

use au_contracts::engine::SmartRules;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, TrackId, UnixMs};
use au_contracts::model::{PlaylistKind, SyncState};
use rusqlite::Connection;

pub(crate) use self::meta::load_playlists;
use crate::db::Db;

/// A new playlist to store.
#[derive(Clone, Debug, PartialEq)]
pub struct NewPlaylist {
    pub name: String,
    pub kind: PlaylistKind,
    pub source: Option<SourceId>,
    /// For smart playlists.
    pub rules: Option<SmartRules>,
    pub sync: SyncState,
}

impl NewPlaylist {
    /// A local playlist the user edits by hand.
    pub fn manual(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: PlaylistKind::Manual,
            source: None,
            rules: None,
            sync: SyncState::LocalOnly,
        }
    }
}

/// Where a playlist came from and how far it agrees with its server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistSyncInfo {
    pub source: Option<SourceId>,
    pub remote_key: Option<String>,
    pub remote_rev: Option<String>,
    pub base_json: Option<String>,
}

/// One entry of a playlist. The rank names its place, so the same song may appear twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistItem {
    pub rank: String,
    pub track: TrackId,
    pub added_at: UnixMs,
}

/// A page of playlist entries and how many entries the playlist has in all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaylistPage {
    pub items: Vec<PlaylistItem>,
    pub total: u32,
}

/// Reads and edits playlists.
#[derive(Clone)]
pub struct PlaylistRepo {
    pub(super) db: Db,
}

impl PlaylistRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

pub(super) fn playlist_exists(conn: &Connection, id: PlaylistId) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM playlists WHERE id = ?1)", [id.0], |row| {
        row.get(0)
    })
}

pub(super) fn track_exists(conn: &Connection, id: TrackId) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM tracks WHERE id = ?1)", [id.0], |row| {
        row.get(0)
    })
}

pub(super) fn not_found(what: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("no such {what}"))
}

pub(super) fn corrupted(message: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidColumnType(0, message.to_owned(), rusqlite::types::Type::Text)
}
