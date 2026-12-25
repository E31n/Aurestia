//! Errors from the decoders, in the shape the rest of Aurestia uses.

use std::io;

use au_contracts::error::{CoreError, ErrorCode};
use symphonia::core::errors::Error as SymError;

pub(super) fn sym_error(err: SymError) -> CoreError {
    match err {
        SymError::IoError(error) => read_error(error, ErrorCode::MediaUnplayable),
        SymError::DecodeError(message) => CoreError::new(ErrorCode::Corrupt, format!("malformed audio: {message}")),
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

pub(super) fn io_corrupt(err: io::Error) -> CoreError {
    read_error(err, ErrorCode::Corrupt)
}

const NOT_YET: &str = "the bytes are still on their way";

pub(crate) fn not_yet() -> CoreError {
    CoreError::new(ErrorCode::Timeout, NOT_YET)
}

/// A stream says itself what is wrong with it: that a part has not arrived yet, or an error of ours.
fn read_error(error: io::Error, otherwise: ErrorCode) -> CoreError {
    if error.kind() == io::ErrorKind::WouldBlock {
        return not_yet();
    }
    match error.get_ref().and_then(|inner| inner.downcast_ref::<CoreError>()) {
        Some(own) => own.clone(),
        None => CoreError::new(otherwise, format!("audio read failed: {error}")),
    }
}

/// Whether this only means that a part of a stream has not arrived yet. The decoder has lost its place then:
/// [`seek_frame`](super::Decoder::seek_frame) to the next frame that is needed, once more has come.
pub fn is_not_yet(error: &CoreError) -> bool {
    error.code == ErrorCode::Timeout && error.message == NOT_YET
}
