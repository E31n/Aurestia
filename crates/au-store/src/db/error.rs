//! Turning `rusqlite` and file system errors into [`CoreError`].

use au_contracts::error::{CoreError, ErrorCode};
use rusqlite::ffi::ErrorCode as SqliteCode;

pub(super) fn map_sqlite(err: rusqlite::Error) -> CoreError {
    let code = match &err {
        rusqlite::Error::SqliteFailure(inner, _) => match inner.code {
            SqliteCode::DiskFull => ErrorCode::StorageFull,
            SqliteCode::DatabaseCorrupt | SqliteCode::NotADatabase => ErrorCode::Corrupt,
            _ => ErrorCode::Internal,
        },
        _ => ErrorCode::Internal,
    };
    let message = match &err {
        rusqlite::Error::InvalidPath(_) => "database path is not usable".to_owned(),
        _ => err.to_string(),
    };
    CoreError::new(code, message)
}

#[cfg(not(target_family = "wasm"))]
pub(super) fn map_io(err: std::io::Error) -> CoreError {
    let code = match err.kind() {
        std::io::ErrorKind::StorageFull => ErrorCode::StorageFull,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, err.to_string())
}
