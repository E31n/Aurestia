//! The engine worker owns the Web Lock, OPFS handles and one SQLite connection, in that order.

mod worker;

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

pub(crate) async fn open(cfg: DbConfig, _rt: Arc<dyn Runtime>) -> Result<Db, CoreError> {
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

    let lock = worker::Lock::acquire().await?;
    let pool = Pool(install::<WasmOsCallback>(&OpfsSAHPoolCfg::default(), true).await.map_err(map_opfs)?);
    // install reuses the previous registration without reacquiring its sync access handles.
    pool.0.resume().await.map_err(map_opfs)?;
    let used = pool.0.len().map_err(map_opfs)?;
    pool.0.ensure_capacity(used + 4).await.map_err(map_opfs)?;
    let conn = Connection::open_with_flags(&name, rusqlite::OpenFlags::default() - rusqlite::OpenFlags::SQLITE_OPEN_URI)
        .map_err(map_sqlite)?;
    setup::configure(&conn, Some("TRUNCATE"))?;
    Ok(Db::new(worker::executor(conn, pool, lock), None))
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
            let name = Reflect::get(&value, &"name".into()).ok().and_then(|name| name.as_string());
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
