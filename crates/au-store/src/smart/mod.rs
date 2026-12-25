//! Smart playlists as SQL.

mod fold;
mod graph;
mod sql;

use std::hash::{DefaultHasher, Hash, Hasher};

use au_contracts::engine::{SmartRules, TrackFilter, TrackPage, TrackSort, TrackSortKey};
use au_contracts::error::CoreError;
use au_contracts::ids::{CoverId, PlaylistId, TrackId, UnixMs};
use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, params_from_iter};

pub use fold::{fold_text, nfkc};

use crate::db::Db;
use crate::library::{load_tracks, track_filter};
use crate::playlists::PlaylistRepo;

/// A validated set of rules, optionally tied to the playlist whose daily order it uses.
#[derive(Clone, Debug)]
pub struct Filter {
    rules: SmartRules,
    playlist: Option<PlaylistId>,
}

#[derive(Default)]
pub struct Selection {
    pub ids: Vec<TrackId>,
    pub duration_ms: u64,
    pub cover: Option<CoverId>,
}

impl Filter {
    pub fn new(rules: SmartRules) -> Self {
        Self { rules, playlist: None }
    }

    pub fn playlist(mut self, id: PlaylistId) -> Self {
        self.playlist = Some(id);
        self
    }

    /// Count and page a single ordered result. Only the requested page needs tags and versions.
    pub async fn run(
        self,
        db: &Db,
        now: UnixMs,
        sort: TrackSort,
        offset: u32,
        limit: u32,
    ) -> Result<TrackPage, CoreError> {
        db.read(move |conn| {
            let query = sql::select(conn, &self, now, sort)?;
            let mut stmt = conn.prepare_cached(&query.sql)?;
            let mut rows = stmt.query(params_from_iter(query.params))?;
            let mut total = 0u32;
            let mut ids = Vec::new();
            let limit = limit.min(500) as usize;
            while let Some(row) = rows.next()? {
                if total >= offset && ids.len() < limit {
                    ids.push(row.get(0)?);
                }
                total = total.saturating_add(1);
            }
            let items = load_tracks(conn, &ids)?;
            Ok(TrackPage { items, total, offset })
        })
        .await
    }

    pub async fn ids(self, db: &Db, now: UnixMs, sort: TrackSort) -> Result<Vec<TrackId>, CoreError> {
        db.read(move |conn| read_ids(conn, sql::select(conn, &self, now, sort)?))
            .await
    }

    /// Derive the header and membership together so pages cannot disagree with the count.
    pub async fn selection(self, db: &Db, now: UnixMs) -> Result<Selection, CoreError> {
        db.read(move |conn| {
            let query = sql::select(conn, &self, now, self.rules.sort)?;
            let mut stmt = conn.prepare_cached(&query.sql)?;
            let mut rows = stmt.query(params_from_iter(query.params))?;
            let mut result = Selection::default();
            while let Some(row) = rows.next()? {
                result.ids.push(TrackId(row.get(0)?));
                result.duration_ms += u64::from(row.get::<_, u32>(1)?);
                if result.cover.is_none() {
                    result.cover = row.get::<_, Option<i64>>(2)?.map(CoverId);
                }
            }
            Ok(result)
        })
        .await
    }
}

fn read_ids(conn: &Connection, query: sql::Statement) -> rusqlite::Result<Vec<TrackId>> {
    conn.prepare_cached(&query.sql)?
        .query_map(params_from_iter(query.params), |row| Ok(TrackId(row.get(0)?)))?
        .collect()
}

/// A plain list has no playlist seed. The screen and the queue use the same order.
pub async fn random_ids(
    db: &Db,
    filter: &TrackFilter,
    descending: bool,
    now: UnixMs,
) -> Result<Vec<TrackId>, CoreError> {
    let filter = track_filter(filter)?;
    db.read(move |conn| {
        let sort = TrackSort {
            by: TrackSortKey::Random,
            descending,
        };
        let mut params = filter.params;
        let order = sql::order(sort, now, None, &mut params);
        let sql = format!("SELECT t.id FROM tracks t WHERE {} ORDER BY {order}", filter.clause);
        read_ids(conn, sql::Statement { sql, params })
    })
    .await
}

pub(crate) fn cyclic(conn: &Connection, id: PlaylistId, rules: &SmartRules) -> rusqlite::Result<bool> {
    Ok(graph::graph(conn, Some(id), rules)?.cyclic)
}

impl PlaylistRepo {
    pub async fn smart_rules(&self, id: PlaylistId) -> Result<Option<SmartRules>, CoreError> {
        self.db.read(move |conn| graph::stored(conn, id)).await
    }
}

pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;
    conn.create_scalar_function("au_fold", 1, flags, |ctx| {
        let text = ctx.get::<String>(0)?;
        Ok(fold(&text))
    })?;
    conn.create_scalar_function("au_shuffle", 3, flags, |ctx| {
        let mut hash = DefaultHasher::new();
        (ctx.get::<i64>(0)?, ctx.get::<i64>(1)?, ctx.get::<i64>(2)?).hash(&mut hash);
        Ok(hash.finish() as i64)
    })
}

fn fold(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        fold_text(text)
    }
}
