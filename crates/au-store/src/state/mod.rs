//! Likes, ratings, plays, bookmarks, statistics.

mod bookmarks;
mod likes;
mod plays;
mod stats;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, UnixMs, VersionId};
use au_contracts::library::StateField;

use crate::db::Db;

pub use self::likes::STATE_LANE;
pub use self::plays::{HistoryItem, HistoryPage, PlayRecord};

/// Which side of a song's state a version keeps in the database.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StateKind {
    Liked,
    Rating,
}

/// One `version_state` row of a source, with the app's value and what waits for the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompareRow {
    pub version: VersionId,
    pub track: TrackId,
    pub source: SourceId,
    pub item: String,
    pub kind: StateKind,
    /// The app's value for the track this version belongs to now.
    pub app: StateField,
    /// What the server said in the scan.
    pub seen: StateField,
    /// What both sides last agreed on. `None` when they have not agreed yet.
    pub base: Option<StateField>,
    pub base_at: Option<UnixMs>,
    /// Whether an outbox entry for this source, item and field waits.
    pub waiting: bool,
}

/// Likes, ratings, plays, bookmarks and statistics.
#[derive(Clone)]
pub struct StateRepo {
    db: Db,
}

impl StateRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

const PLAY_CAP_MS: u64 = 4 * 60 * 1000;
const SKIP_BELOW_MS: u32 = 30_000;

fn counts_as_play(duration_ms: u32, played_ms: u32) -> bool {
    let threshold = u64::from(duration_ms) / 2;
    u64::from(played_ms) >= threshold.min(PLAY_CAP_MS)
}

fn counts_as_skip(played_ms: u32, completed: bool) -> bool {
    !completed && played_ms < SKIP_BELOW_MS
}

fn invalid(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}

fn state_kind(field: StateField) -> Result<StateKind, CoreError> {
    match field {
        StateField::Liked { .. } => Ok(StateKind::Liked),
        StateField::Rating { stars } => {
            if stars.is_some_and(|stars| !(1..=5).contains(&stars)) {
                return Err(invalid("a rating is from 1 to 5 stars"));
            }
            Ok(StateKind::Rating)
        }
        _ => Err(invalid("this kind of state cannot be saved")),
    }
}

fn encode_state(field: StateField) -> Result<i64, CoreError> {
    match field {
        StateField::Liked { on } => Ok(if on { 1 } else { 0 }),
        StateField::Rating { stars } => match stars {
            Some(stars) if (1..=5).contains(&stars) => Ok(i64::from(stars)),
            Some(_) => Err(invalid("a rating is from 1 to 5 stars")),
            None => Ok(0),
        },
        _ => Err(invalid("this kind of state cannot be saved")),
    }
}

fn decode_state(kind: StateKind, value: i64) -> StateField {
    match kind {
        StateKind::Liked => StateField::Liked { on: value != 0 },
        StateKind::Rating => StateField::Rating {
            stars: u8::try_from(value)
                .ok()
                .filter(|stars| (1..=5).contains(stars)),
        },
    }
}

fn field_name(kind: StateKind) -> &'static str {
    match kind {
        StateKind::Liked => "liked",
        StateKind::Rating => "rating",
    }
}
