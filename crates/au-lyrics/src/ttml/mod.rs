//! TTML files.

mod content;
mod finish;
mod parse;
mod time;
mod tree;

pub use parse::parse_ttml;

use au_contracts::error::{CoreError, ErrorCode};

fn invalid(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::InvalidInput, message)
}
