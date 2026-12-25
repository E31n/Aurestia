//! Favourites and ratings. SRC-08 fills this; the capability bits are off until then.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::rt::BoxFut;

pub(crate) fn set_liked<'a>(id: SourceId) -> BoxFut<'a, Result<(), CoreError>> {
    crate::unsupported(id)
}

pub(crate) fn set_rating<'a>(id: SourceId) -> BoxFut<'a, Result<(), CoreError>> {
    crate::unsupported(id)
}
