//! Playlists, filled in by SRC-06.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::{PlaylistWrite, RemotePlaylist};
use au_contracts::rt::BoxFut;

fn unsupported<'a, T: 'a>(id: SourceId) -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async move {
        Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(id))
    })
}

pub(crate) fn playlists<'a>(id: SourceId) -> BoxFut<'a, Result<Vec<RemotePlaylist>, CoreError>> {
    unsupported(id)
}

pub(crate) fn write_playlist<'a>(
    id: SourceId,
    _change: &'a PlaylistWrite,
) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
    unsupported(id)
}
