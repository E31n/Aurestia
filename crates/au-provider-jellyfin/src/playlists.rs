//! Playlists. SRC-08 fills this; the capability bits are off until then.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::provider::RemotePlaylist;
use au_contracts::rt::BoxFut;

pub(crate) fn playlists<'a>(id: SourceId) -> BoxFut<'a, Result<Vec<RemotePlaylist>, CoreError>> {
    crate::unsupported(id)
}

pub(crate) fn write_playlist<'a>(id: SourceId) -> BoxFut<'a, Result<RemotePlaylist, CoreError>> {
    crate::unsupported(id)
}
