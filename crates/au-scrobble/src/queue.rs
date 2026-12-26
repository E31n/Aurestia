//! The outbox lanes that keep finished plays until a service takes them.

use au_contracts::error::CoreError;
use au_contracts::ids::UnixMs;
use au_contracts::rt::BoxFut;
use au_store::db::Db;
use au_store::outbox::{FailOutcome, OutboxEntry, OutboxRepo};
use serde::de::DeserializeOwned;

use crate::play::{Play, ServerPlay};

pub const LISTENBRAINZ_LANE: &str = "scrobble:listenbrainz";
pub const LASTFM_LANE: &str = "scrobble:lastfm";
pub const SERVER_LANE: &str = "scrobble:server";
/// Most scrobbles Last.fm takes in one `track.scrobble` request.
pub const LASTFM_BATCH: u32 = 50;
/// Most listens ListenBrainz takes in one request.
pub const LISTENBRAINZ_BATCH: u32 = 100;

/// One waiting outbox entry, read back as its lane's payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pending<T> {
    pub id: i64,
    pub attempts: u32,
    pub payload: T,
}

/// The scrobbling lanes of the outbox.
#[derive(Clone)]
pub struct Queue {
    outbox: OutboxRepo,
}

impl Queue {
    pub fn new(db: Db) -> Self {
        Self {
            outbox: OutboxRepo::new(db),
        }
    }

    /// Queues one play for ListenBrainz or Last.fm. A second copy of the same play replaces the first.
    pub fn push_play(&self, lane: &str, play: Play, now: UnixMs) -> BoxFut<'static, Result<i64, CoreError>> {
        let lane = lane.to_owned();
        let outbox = self.outbox.clone();
        Box::pin(async move {
            let key = play.dedupe_key();
            outbox.push(&lane, Some(&key), None, &play, now).await
        })
    }

    /// Queues one play for the server source it came from.
    pub fn push_server(&self, play: ServerPlay, now: UnixMs) -> BoxFut<'static, Result<i64, CoreError>> {
        let outbox = self.outbox.clone();
        Box::pin(async move {
            let key = play.dedupe_key();
            outbox
                .push(SERVER_LANE, Some(&key), Some(play.source), &play, now)
                .await
        })
    }

    /// The plays of one service that may be tried at `now`, oldest first.
    pub fn due_plays(
        &self,
        lane: &str,
        now: UnixMs,
        limit: u32,
    ) -> BoxFut<'static, Result<Vec<Pending<Play>>, CoreError>> {
        let lane = lane.to_owned();
        let outbox = self.outbox.clone();
        Box::pin(async move {
            let entries = outbox.due(&lane, now, limit).await?;
            decode(entries)
        })
    }

    /// The server reports that may be tried at `now`, oldest first.
    pub fn due_servers(&self, now: UnixMs, limit: u32) -> BoxFut<'static, Result<Vec<Pending<ServerPlay>>, CoreError>> {
        let outbox = self.outbox.clone();
        Box::pin(async move {
            let entries = outbox.due(SERVER_LANE, now, limit).await?;
            decode(entries)
        })
    }

    /// How long until the next entry of `lane` is due, at most `cap_ms`. `None`: nothing waits in that lane.
    pub fn next_due_ms(&self, lane: &str, now: UnixMs, cap_ms: u64) -> BoxFut<'static, Result<Option<u64>, CoreError>> {
        let lane = lane.to_owned();
        let outbox = self.outbox.clone();
        Box::pin(async move {
            let entries = outbox.due(&lane, UnixMs::MAX, u32::MAX).await?;
            let next = entries.iter().map(|entry| entry.next_attempt_at).min();
            Ok(next.map(|next| {
                let wait = u64::try_from(next.saturating_sub(now).max(1)).unwrap_or(u64::MAX);
                wait.min(cap_ms)
            }))
        })
    }

    /// Removes an entry the service accepted.
    pub fn succeed(&self, id: i64) -> BoxFut<'static, Result<(), CoreError>> {
        let outbox = self.outbox.clone();
        Box::pin(async move { outbox.succeed(id).await })
    }

    /// Records a failed attempt until `retry_at`.
    pub fn fail(&self, id: i64, retry_at: UnixMs) -> BoxFut<'static, Result<FailOutcome, CoreError>> {
        let outbox = self.outbox.clone();
        Box::pin(async move { outbox.fail(id, retry_at).await })
    }

    /// Removes every entry of `lane`, for a logout.
    pub fn clear_lane(&self, lane: &str) -> BoxFut<'static, Result<(), CoreError>> {
        let lane = lane.to_owned();
        let outbox = self.outbox.clone();
        Box::pin(async move {
            for entry in outbox.due(&lane, UnixMs::MAX, u32::MAX).await? {
                outbox.succeed(entry.id).await?;
            }
            Ok(())
        })
    }
}

fn decode<T: DeserializeOwned>(entries: Vec<OutboxEntry>) -> Result<Vec<Pending<T>>, CoreError> {
    entries
        .into_iter()
        .map(|entry| {
            Ok(Pending {
                id: entry.id,
                attempts: entry.attempts,
                payload: entry.payload()?,
            })
        })
        .collect()
}
