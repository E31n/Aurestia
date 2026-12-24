//! Downloads, caches, lyrics, art, covers and analysis.

mod analysis;
mod art;
mod cache;
mod covers;
mod downloads;
mod lyrics;
mod lyrics_miss;
mod text;

use crate::db::Db;

pub use self::analysis::{AnalysisTarget, TrackAnalysis};
pub use self::art::ArtCacheEntry;
pub use self::cache::CacheEntry;
pub use self::covers::CoverRecord;
pub use self::downloads::DownloadRecord;
pub use self::lyrics::StoredLyrics;
pub use self::lyrics_miss::LYRICS_MISS_TTL_MS;

/// Downloads, caches, lyrics, art, covers and analysis.
#[derive(Clone)]
pub struct MediaRepo {
    db: Db,
}

impl MediaRepo {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}
