//! Safe decoding, and the cover cache.

mod covers;
mod decode;

pub use covers::{CoverFetch, Covers, DEFAULT_CACHE_BYTES};
pub use decode::{Rgba, decode};
