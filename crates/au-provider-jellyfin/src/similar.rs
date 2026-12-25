//! Similar tracks. SRC-08 fills this; the capability bit is off until then.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::provider::SimilarItem;
use au_contracts::rt::BoxFut;

pub(crate) fn similar<'a>(id: SourceId) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
    crate::unsupported(id)
}
