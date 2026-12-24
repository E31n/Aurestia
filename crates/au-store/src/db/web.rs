//! Opening a database in a browser worker: one connection, memory or the OPFS `sahpool` VFS.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::Runtime;
use rusqlite::Connection;
use sqlite_wasm_vfs::sahpool::{OpfsSAHError, OpfsSAHPoolCfg, install};

use super::error::map_sqlite;
use super::executor::DirectExecutor;
use super::setup;
use super::{Db, DbConfig, DbLocation};

pub(super) async fn open(cfg: DbConfig, _rt: Arc<dyn Runtime>) -> Result<Db, CoreError> {
    let (conn, journal) = match cfg.location {
        DbLocation::Memory => (Connection::open_in_memory().map_err(map_sqlite)?, None),
        DbLocation::Opfs(name) => {
            let config = OpfsSAHPoolCfg::default();
            let _pool = install::<sqlite_wasm_rs::WasmOsCallback>(&config, true)
                .await
                .map_err(map_opfs)?;
            let conn = Connection::open(name.as_str()).map_err(map_sqlite)?;
            (conn, Some("TRUNCATE"))
        }
        DbLocation::File(_) => {
            return Err(CoreError::new(
                ErrorCode::Unsupported,
                "files are not available in the browser",
            ));
        }
    };
    setup::configure(&conn, journal)?;
    Ok(Db::from_executor(Arc::new(DirectExecutor::new(conn))))
}

fn map_opfs(err: OpfsSAHError) -> CoreError {
    let code = match &err {
        OpfsSAHError::NotSupported => ErrorCode::Unsupported,
        OpfsSAHError::FileInUse(_)
        | OpfsSAHError::FilesInUse
        | OpfsSAHError::DirectoryInUse(_)
        | OpfsSAHError::ConfigurationMismatch => ErrorCode::Conflict,
        _ => ErrorCode::Internal,
    };
    CoreError::new(code, err.to_string())
}
