//! The ports a finder asks for lyrics that are already near the song.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::model::Track;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};

/// Lyrics of one server for a song.
#[derive(Clone, Debug)]
pub struct ServerLyrics {
    pub source: SourceId,
    pub raw: Vec<RawLyrics>,
}

/// Embedded tags, sidecar files and the track's servers.
pub trait Places: MaybeSend + MaybeSync {
    fn embedded(&self, track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>>;
    fn sidecar(&self, track: &Track) -> BoxFut<'_, Result<Vec<RawLyrics>, CoreError>>;
    fn server(&self, track: &Track) -> BoxFut<'_, Result<Vec<ServerLyrics>, CoreError>>;
}

/// What one [`Finder::find`](super::Finder::find) needs besides the song and the finder itself.
pub struct FindCtx<'a> {
    pub places: &'a dyn Places,
    /// `true` when the song is not playing yet, so lrclib's background limits apply.
    pub background: bool,
}
