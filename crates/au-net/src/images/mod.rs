//! Safe decoding, and the cover cache.

mod collage;
mod covers;
mod decode;

pub use collage::collage;
pub use covers::{CoverFetch, Covers, DEFAULT_CACHE_BYTES};
pub use decode::{Rgba, decode};

/// Keep a bounded, orientation-correct copy without the picked file's metadata.
pub fn imported_cover(bytes: &[u8]) -> Result<Vec<u8>, au_contracts::error::CoreError> {
    decode::encode_jpeg(decode(bytes, decode::MAX_COVER_SIDE)?, 1024)
}
