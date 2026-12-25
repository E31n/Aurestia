//! Playback reports, filled in by SRC-06.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::provider::PlaybackReport;
use au_contracts::rt::BoxFut;

fn unsupported<'a, T: 'a>(id: SourceId) -> BoxFut<'a, Result<T, CoreError>> {
    Box::pin(async move {
        Err(CoreError::new(ErrorCode::Unsupported, "this source cannot do that").from_source(id))
    })
}

pub(crate) fn report<'a>(id: SourceId, _event: &'a PlaybackReport) -> BoxFut<'a, Result<(), CoreError>> {
    unsupported(id)
}
