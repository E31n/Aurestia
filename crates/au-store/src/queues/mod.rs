//! Queues and the entries that belong to them.

use std::collections::{HashMap, HashSet};

use au_contracts::engine::{ItemOrigin, QueueEntry, RepeatMode, ShuffleMode};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{QueueId, UnixMs};
use au_contracts::rt::BoxFut;
use rusqlite::{OptionalExtension, params};

use crate::db::Db;

mod load;

/// One entry of a queue with the name it keeps while it lives there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueSlot {
    pub ordinal: u32,
    pub entry: QueueEntry,
}

/// What is saved about a queue's entries and playback state.
#[derive(Clone, Debug, PartialEq)]
pub struct QueueItems {
    /// Entries in base order.
    pub base: Vec<QueueSlot>,
    /// Ordinals in play order.
    pub play: Vec<u32>,
    pub current: Option<u32>,
    pub position_ms: u32,
    pub shuffle: ShuffleMode,
    pub repeat: RepeatMode,
    pub seed: u64,
    pub speed: f32,
}

/// A queue as it was saved.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadedQueue {
    pub id: QueueId,
    pub name: String,
    pub icon: String,
    pub sort: i64,
    pub active: bool,
    /// Entries in base order.
    pub base: Vec<QueueSlot>,
    /// Ordinals in play order.
    pub play: Vec<u32>,
    pub current: Option<u32>,
    pub position_ms: u32,
    pub shuffle: ShuffleMode,
    pub repeat: RepeatMode,
    pub seed: u64,
    pub speed: f32,
    pub updated_at: UnixMs,
}

/// What to remember when leaving the player, without replacing any entries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QueueResume {
    pub queue: QueueId,
    pub current: Option<u32>,
    pub position_ms: u32,
    pub speed: f32,
}

/// Reads and writes queues.
#[derive(Clone)]
pub struct QueueRepo {
    pub(super) db: Db,
}

impl QueueRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    /// Creates a queue and makes it the active one.
    pub fn create(&self, name: String, icon: String, now: UnixMs) -> BoxFut<'static, Result<QueueId, CoreError>> {
        self.create_after(name, icon, now, None)
    }

    /// Save the previous queue and make a new one current in the same transaction.
    pub fn create_after(
        &self,
        name: String,
        icon: String,
        now: UnixMs,
        leaving: Option<QueueResume>,
    ) -> BoxFut<'static, Result<QueueId, CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<QueueId, CoreError>>("create queue", move |tx| {
                if let Some(resume) = leaving
                    && !save_resume(tx, resume)?
                {
                    return Ok(Err(not_found("queue")));
                }
                let sort: i64 = tx.query_row("SELECT COALESCE(MAX(sort), -1) + 1 FROM queues", [], |row| row.get(0))?;
                tx.execute("UPDATE queues SET active = 0 WHERE active <> 0", [])?;
                tx.execute(
                    "INSERT INTO queues(name, icon, sort, active, updated_at) VALUES (?1, ?2, ?3, 1, ?4)",
                    params![name, icon, sort, now],
                )?;
                let id = QueueId(tx.last_insert_rowid());
                Ok(Ok(id))
            })
            .await?
        })
    }

    /// Changing the active queue and saving the old clock must survive a restart together.
    pub fn activate(&self, queue: QueueId, leaving: QueueResume) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("activate queue", move |tx| {
                let exists: bool =
                    tx.query_row("SELECT EXISTS(SELECT 1 FROM queues WHERE id = ?1)", [queue.0], |row| {
                        row.get(0)
                    })?;
                if !exists || !save_resume(tx, leaving)? {
                    return Ok(Err(not_found("queue")));
                }
                tx.execute(
                    "UPDATE queues SET active = (id = ?1) WHERE active <> 0 OR id = ?1",
                    [queue.0],
                )?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Speed can change without a seek or an edit to the queue.
    pub fn save_speed(&self, queue: QueueId, speed: f32) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("save queue speed", move |tx| {
                let changed = tx.execute(
                    "UPDATE queues SET speed = ?1 WHERE id = ?2",
                    params![f64::from(speed), queue.0],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("queue")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    pub fn rename(&self, queue: QueueId, name: String, now: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("rename queue", move |tx| {
                let changed = tx.execute(
                    "UPDATE queues SET name = ?1, updated_at = ?2 WHERE id = ?3",
                    params![name, now, queue.0],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("queue")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Deletes a queue. The last queue stays, and deleting the active queue activates the newest remaining one.
    pub fn delete(&self, queue: QueueId) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("delete queue", move |tx| {
                let active: Option<bool> = tx
                    .query_row("SELECT active FROM queues WHERE id = ?1", [queue.0], |row| {
                        row.get::<_, i64>(0).map(|value| value != 0)
                    })
                    .optional()?;
                let Some(active) = active else {
                    return Ok(Err(not_found("queue")));
                };
                let next: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM queues WHERE id <> ?1 ORDER BY id DESC LIMIT 1",
                        [queue.0],
                        |row| row.get(0),
                    )
                    .optional()?;
                let Some(next) = next else {
                    return Ok(Err(CoreError::new(
                        ErrorCode::Conflict,
                        "the last queue cannot be deleted",
                    )));
                };
                // Do not let the item trigger walk the cascade that removes this queue.
                tx.execute("UPDATE queues SET current_ordinal = NULL WHERE id = ?1", [queue.0])?;
                tx.execute("DELETE FROM queues WHERE id = ?1", [queue.0])?;
                if active {
                    tx.execute("UPDATE queues SET active = CASE WHEN id = ?1 THEN 1 ELSE 0 END", [next])?;
                }
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Replaces the entries and saved state of a queue in one transaction.
    pub fn save_items(&self, queue: QueueId, items: QueueItems, now: UnixMs) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("save queue items", move |tx| {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM queues WHERE id = ?1)",
                    [queue.0],
                    |row| row.get(0),
                )?;
                if !exists {
                    return Ok(Err(not_found("queue")));
                }
                let mut index_of: HashMap<u32, usize> = HashMap::with_capacity(items.base.len());
                for (index, slot) in items.base.iter().enumerate() {
                    if index_of.insert(slot.ordinal, index).is_some() {
                        return Ok(Err(CoreError::new(
                            ErrorCode::InvalidInput,
                            "a queue entry ordinal appears twice",
                        )));
                    }
                }
                let mut play: Vec<u32> = Vec::with_capacity(items.base.len());
                let mut seen: HashSet<u32> = HashSet::with_capacity(items.base.len());
                for &ordinal in &items.play {
                    if index_of.contains_key(&ordinal) && seen.insert(ordinal) {
                        play.push(ordinal);
                    }
                }
                for slot in &items.base {
                    if seen.insert(slot.ordinal) {
                        play.push(slot.ordinal);
                    }
                }
                let current = match items.current {
                    Some(ordinal) if index_of.contains_key(&ordinal) => Some(ordinal),
                    Some(_) => play.first().copied(),
                    None => None,
                };
                let mut play_order: HashMap<u32, i64> = HashMap::with_capacity(play.len());
                for (index, &ordinal) in play.iter().enumerate() {
                    play_order.insert(ordinal, i64::try_from(index).unwrap_or(i64::MAX));
                }
                // The trigger must not chase a current entry while these rows are being replaced.
                tx.execute(
                    "UPDATE queues SET current_ordinal = NULL WHERE id = ?1",
                    [queue.0],
                )?;
                tx.execute("DELETE FROM queue_items WHERE queue_id = ?1", [queue.0])?;
                {
                    let mut insert = tx.prepare(
                        "INSERT INTO queue_items(queue_id, ordinal, base_order, play_order, track_id, origin) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    )?;
                    for (index, slot) in items.base.iter().enumerate() {
                        let base_order = i64::try_from(index).unwrap_or(i64::MAX);
                        let play_place = play_order.get(&slot.ordinal).copied().unwrap_or(base_order);
                        insert.execute(params![
                            queue.0,
                            slot.ordinal,
                            base_order,
                            play_place,
                            slot.entry.track.0,
                            origin_text(slot.entry.origin),
                        ])?;
                    }
                }
                tx.execute(
                    "UPDATE queues SET current_ordinal = ?1, position_ms = ?2, shuffle = ?3, shuffle_seed = ?4, repeat_mode = ?5, speed = ?6, updated_at = ?7 WHERE id = ?8",
                    params![
                        current,
                        items.position_ms,
                        shuffle_text(items.shuffle),
                        items.seed as i64,
                        repeat_text(items.repeat),
                        f64::from(items.speed),
                        now,
                        queue.0,
                    ],
                )?;
                Ok(Ok(()))
            })
            .await?
        })
    }

    /// Saves only the current entry and position.
    pub fn save_position(
        &self,
        queue: QueueId,
        ordinal: u32,
        position_ms: u32,
    ) -> BoxFut<'static, Result<(), CoreError>> {
        let db = self.db.clone();
        Box::pin(async move {
            db.write::<Result<(), CoreError>>("save queue position", move |tx| {
                let changed = tx.execute(
                    "UPDATE queues SET current_ordinal = ?1, position_ms = ?2 WHERE id = ?3",
                    params![ordinal, position_ms, queue.0],
                )?;
                if changed == 0 {
                    return Ok(Err(not_found("queue")));
                }
                Ok(Ok(()))
            })
            .await?
        })
    }
}

fn save_resume(tx: &rusqlite::Transaction<'_>, resume: QueueResume) -> rusqlite::Result<bool> {
    let changed = tx.execute(
        "UPDATE queues SET current_ordinal = ?1, position_ms = ?2, speed = ?3 WHERE id = ?4",
        params![
            resume.current,
            resume.position_ms,
            f64::from(resume.speed),
            resume.queue.0
        ],
    )?;
    Ok(changed != 0)
}

fn not_found(what: &str) -> CoreError {
    CoreError::new(ErrorCode::NotFound, format!("no such {what}"))
}

fn shuffle_text(mode: ShuffleMode) -> &'static str {
    match mode {
        ShuffleMode::Off => "off",
        ShuffleMode::Tracks => "tracks",
        ShuffleMode::Albums => "albums",
        ShuffleMode::Smart => "smart",
        _ => "off",
    }
}

fn repeat_text(mode: RepeatMode) -> &'static str {
    match mode {
        RepeatMode::Off => "off",
        RepeatMode::All => "all",
        RepeatMode::One => "one",
        _ => "off",
    }
}

fn origin_text(origin: ItemOrigin) -> &'static str {
    match origin {
        ItemOrigin::Context => "context",
        ItemOrigin::UserNext => "userNext",
        ItemOrigin::Autoplay => "autoplay",
        _ => "context",
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use au_testkit::FakeRuntime;

    use super::*;
    use crate::db::{DbConfig, DbLocation};

    #[test]
    fn activating_saves_the_previous_clock_only_for_a_real_destination() {
        let rt = FakeRuntime::new();
        let cfg = DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        };
        let repo = QueueRepo::new(rt.block_on(Db::open(cfg, rt.clone())).unwrap());
        let one = rt.block_on(repo.create("One".into(), "music".into(), 1)).unwrap();
        let two = rt.block_on(repo.create("Two".into(), "run".into(), 2)).unwrap();
        let leaving = QueueResume {
            queue: two,
            current: None,
            position_ms: 12_345,
            speed: 1.25,
        };
        let error = rt.block_on(repo.activate(QueueId(99), leaving)).unwrap_err();
        assert_eq!(error.code, ErrorCode::NotFound);
        let before = rt.block_on(repo.load_all()).unwrap();
        assert!(before[1].active);
        assert_eq!(before[1].position_ms, 0);
        rt.block_on(repo.activate(one, leaving)).unwrap();
        let after = rt.block_on(repo.load_all()).unwrap();
        assert!(after[0].active && !after[1].active);
        assert_eq!((after[1].position_ms, after[1].speed), (12_345, 1.25));
    }
}
