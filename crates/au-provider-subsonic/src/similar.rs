//! Similar songs, filled in by SRC-06.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::SimilarItem;
use au_contracts::rt::BoxFut;

fn unsupported<'a, T: 'a>(id: SourceId) -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async move {
        Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(id))
    })
}

pub(crate) fn similar<'a>(
    id: SourceId,
    _item: &'a str,
    _limit: u32,
) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
    unsupported(id)
}
