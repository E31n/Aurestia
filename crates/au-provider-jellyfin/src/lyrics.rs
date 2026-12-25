//! Lyrics. SRC-08 fills this; the capability bits are off until then.

use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::lyrics::RawLyrics;
use au_contracts::rt::BoxFut;

pub(crate) fn lyrics<'a>(id: SourceId) -> BoxFut<'a, Result<Vec<RawLyrics>, CoreError>> {
    crate::unsupported(id)
}
