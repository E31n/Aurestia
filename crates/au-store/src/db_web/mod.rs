//! The engine worker owns the Web Lock, OPFS handles and one SQLite connection, in that order.

mod backup;
mod worker;

pub(crate) use backup::vacuum_into;

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::Runtime;
use js_sys::Reflect;
use rusqlite::Connection;
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_rs::vfs::{VfsErrorCode, VfsFilesManager};
use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfg, OpfsSAHPoolUtil, install};

use crate::db::error::map_sqlite;
use crate::db::executor::DirectExecutor;
use crate::db::{Db, DbConfig, DbLocation, setup};

pub(crate) async fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> Result<Db, CoreError> {
    let name = match cfg.location {
        DbLocation::Memory => {
            let conn = Connection::open_in_memory().map_err(map_sqlite)?;
            setup::configure(&conn, None)?;
            return Ok(Db::new(Arc::new(DirectExecutor::new(conn)), None));
        }
        DbLocation::File(_) => {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "files are not available in the browser",
            ));
        }
        DbLocation::Opfs(name) => name,
    };

    backup::validate(&name)?;
    let lock = worker::Lock::acquire().await?;
    let pool = Pool(
        install::<WasmOsCallback>(&OpfsSAHPoolCfg::default(), true)
            .await
            .map_err(map_opfs)?,
    );
    // install reuses the previous registration without reacquiring its sync access handles.
    pool.0.resume().await.map_err(map_opfs)?;
    // The main database and its journal, today's snapshot, then a manual backup and its journal.
    let used = pool.0.len().map_err(map_opfs)?;
    pool.0.ensure_capacity(used + 5).await.map_err(map_opfs)?;

    let now = rt.unix_ms();
    let existing = if backup::interrupted(&pool.0, &name)? {
        None
    } else {
        match prepare(&name) {
            Ok(conn) => Some(conn),
            Err(err) if err.code == ErrorCode::Corrupt => None,
            Err(err) => return Err(err),
        }
    };
    let (conn, recovered) = match existing {
        Some(conn) => (conn, None),
        None => {
            let recovered = backup::recover(&pool.0, &name, now)?;
            (prepare(&name)?, Some(recovered))
        }
    };
    if let Err(error) = backup::daily(&pool.0, &conn, &name, now) {
        tracing::warn!(code = ?error.code, "daily database backup failed");
    }
    Ok(Db::new(worker::executor(conn, pool, lock), recovered))
}

fn prepare(name: &str) -> Result<Connection, CoreError> {
    let flags = rusqlite::OpenFlags::default() - rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let conn = Connection::open_with_flags(name, flags).map_err(map_sqlite)?;
    // This first read lets SQLite replay a hot rollback journal after an interrupted transaction.
    let check: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    if !check.eq_ignore_ascii_case("ok") {
        return Err(CoreError::new(ErrorCode::Corrupt, "database check failed"));
    }
    setup::configure(&conn, Some("TRUNCATE"))?;
    conn.execute_batch("PRAGMA cache_size=-16000").map_err(map_sqlite)?;
    Ok(conn)
}

struct Pool(OpfsSAHPoolUtil);

impl Drop for Pool {
    fn drop(&mut self) {
        if let Err(error) = self.0.pause() {
            tracing::warn!(code = ?map_opfs(error).code, "could not release database handles");
        }
    }
}

fn map_opfs(error: OpfsSAHError) -> CoreError {
    let code = match error {
        OpfsSAHError::NotSupported => ErrorCode::Unsupported,
        OpfsSAHError::FileInUse(_)
        | OpfsSAHError::FilesInUse
        | OpfsSAHError::DirectoryInUse(_)
        | OpfsSAHError::Busy
        | OpfsSAHError::ConfigurationMismatch => ErrorCode::Conflict,
        OpfsSAHError::InvalidHeader { .. } | OpfsSAHError::DuplicateFilename(_) | OpfsSAHError::NeedsRecovery => {
            ErrorCode::Corrupt
        }
        OpfsSAHError::InvalidFilename(_) => ErrorCode::InvalidInput,
        OpfsSAHError::NoCapacity => ErrorCode::StorageFull,
        OpfsSAHError::Backend(error) if error.code() == VfsErrorCode::Full => ErrorCode::StorageFull,
        OpfsSAHError::Cleanup { error, .. } => return map_opfs(*error),
        OpfsSAHError::Opfs { value, .. } => {
            let name = Reflect::get(&value, &"name".into())
                .ok()
                .and_then(|name| name.as_string());
            match name.as_deref() {
                Some("QuotaExceededError") => ErrorCode::StorageFull,
                Some("NoModificationAllowedError" | "InvalidStateError") => ErrorCode::Conflict,
                Some("NotAllowedError" | "SecurityError") => ErrorCode::PermissionDenied,
                _ => ErrorCode::Internal,
            }
        }
        _ => ErrorCode::Internal,
    };
    // The browser exception can contain paths.
    CoreError::new(code, "could not access the browser database")
}
