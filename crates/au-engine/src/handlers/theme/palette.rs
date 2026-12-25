//! Turning a cover into its colours.

use au_contracts::engine::CoverData;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::CoverId;
use au_theme::palette::{Palette, palette};

use crate::query::covers;
use crate::spine::EngineCx;

/// The smallest bucket of the cover cache: enough for the 64 × 64 samples of a palette.
const SMALLEST_PX: u32 = 64;

pub(super) async fn palette_of(cx: &EngineCx, id: CoverId) -> Result<Palette, CoreError> {
    let cache = covers::covers(cx)?;
    let data = cache.get(id, SMALLEST_PX).await?;
    let bytes = match data {
        CoverData::Path(path) => cx.files.read(&path).await?,
        CoverData::Bytes(bytes) => bytes,
        _ => return Err(CoreError::new(ErrorCode::Unsupported, "unknown cover data")),
    };
    let image = au_net::images::decode(&bytes, SMALLEST_PX)?;
    Ok(palette(&image.pixels, image.width, image.height))
}
