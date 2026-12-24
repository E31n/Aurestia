//! Errors from the decoders, in the shape the rest of Aurestia uses.

use au_contracts::error::{CoreError, ErrorCode};
use symphonia::core::errors::Error as SymError;

pub(super) fn sym_error(err: SymError) -> CoreError {
    match err {
        SymError::IoError(error) => {
            CoreError::new(ErrorCode::MediaUnplayable, format!("audio read failed: {error}"))
        }
        SymError::DecodeError(message) => {
            CoreError::new(ErrorCode::Corrupt, format!("malformed audio: {message}"))
        }
        SymError::SeekError(kind) => CoreError::new(ErrorCode::Unsupported, format!("seek failed: {kind:?}")),
        SymError::Unsupported(feature) => CoreError::new(ErrorCode::Unsupported, feature.to_string()),
        SymError::LimitError(limit) => CoreError::new(ErrorCode::Unsupported, format!("audio limit reached: {limit}")),
        SymError::ResetRequired => CoreError::new(ErrorCode::Internal, "decoder reset was required"),
        other => CoreError::new(ErrorCode::MediaUnplayable, format!("audio decoding failed: {other:?}")),
    }
}

pub(super) fn corrupt(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, message)
}

pub(super) fn io_corrupt(err: std::io::Error) -> CoreError {
    CoreError::new(ErrorCode::Corrupt, format!("audio source failed: {err}"))
}
