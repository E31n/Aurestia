//! Likes and ratings, filled in by SRC-06.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::rt::BoxFut;

fn unsupported<'a, T: 'a>(id: SourceId) -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async move {
        Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(id))
    })
}

pub(crate) fn set_liked<'a>(id: SourceId, _item: &'a str, _liked: bool) -> BoxFut<'a, Result<(), CoreError>> {
    unsupported(id)
}

pub(crate) fn set_rating<'a>(
    id: SourceId,
    _item: &'a str,
    _rating: Option<u8>,
) -> BoxFut<'a, Result<(), CoreError>> {
    unsupported(id)
}
