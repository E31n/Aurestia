//! Downloads, caches, lyrics, art, covers and analysis.

mod analysis;
mod art;
mod artist_pictures;
mod cache;
mod covers;
mod downloads;
mod found;
mod lyrics;
mod lyrics_miss;
mod lyrics_timing;
mod text;
mod translations;

use crate::db::Db;

pub use self::analysis::{AnalysisTarget, TrackAnalysis};
pub use self::art::ArtCacheEntry;
pub use self::cache::CacheEntry;
pub use self::covers::CoverRecord;
pub use self::downloads::DownloadRecord;
pub(crate) use self::found::song_cover_key;
pub use self::found::{FOUND_COVER_TTL_MS, FoundCover, MissingCover};
pub use self::lyrics::StoredLyrics;
pub(crate) use self::lyrics::move_own_lyrics;
pub use self::lyrics_miss::LYRICS_MISS_TTL_MS;
pub use self::text::WordLine;
pub(crate) use self::text::read_lines;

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
