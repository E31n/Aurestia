//! Lyrics, filled in by SRC-06.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::rt::BoxFut;

fn unsupported<'a, T: 'a>(id: SourceId) -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async move {
        Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(id))
    })
}

pub(crate) fn lyrics<'a>(id: SourceId, _item: &'a str) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
    unsupported(id)
}
