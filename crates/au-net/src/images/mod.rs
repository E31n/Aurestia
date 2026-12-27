//! Safe decoding, and the cover cache.

mod collage;
mod covers;
mod decode;

pub use collage::collage;
pub use covers::{CoverFetch, Covers, DEFAULT_CACHE_BYTES};
pub use decode::{Rgba, decode};
