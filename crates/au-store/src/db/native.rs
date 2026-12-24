//! Opening a database on a desktop or Android device: files, memory, threads and backups.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::Runtime;
use rusqlite::{Connection, OpenFlags};

use super::backup;
use super::error::{map_io, map_sqlite};
use super::executor::DirectExecutor;
use super::setup;
use super::threads::ThreadExecutor;
use super::{Db, DbConfig, DbLocation};

pub(super) fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> Result<Db, CoreError> {
    let now = rt.unix_ms();
    let DbConfig { location, readers } = cfg;
    match location {
        DbLocation::File(path) => open_file(&path, readers, now),
        DbLocation::Memory => {
            let conn = Connection::open_in_memory().map_err(map_sqlite)?;
            setup::configure(&conn, None)?;
            Ok(Db::new(Arc::new(DirectExecutor::new(conn)), None))
        }
        DbLocation::Opfs(_) => Err(CoreError::new(
            ErrorCode::Unsupported,
            "OPFS storage is only available in the browser",
        )),
    }
}

fn open_file(path: &Path, readers: u8, now: i64) -> Result<Db, CoreError> {
    let (writer, recovered) = match prepare(path, now) {
        Ok(writer) => (writer, None),
        Err(err) if err.code == ErrorCode::Corrupt => {
            let recovered = backup::recover(path, now)?;
            tracing::error!(?recovered, "the database was damaged: {}", err.message);
            (prepare(path, now)?, Some(recovered))
        }
        Err(err) => return Err(err),
    };
    let readers = (0..readers.max(1))
        .map(|_| {
            let flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX;
            let reader = Connection::open_with_flags(path, flags).map_err(map_sqlite)?;
            setup::configure_reader(&reader)?;
            Ok(reader)
        })
        .collect::<Result<_, CoreError>>()?;
    Ok(Db::new(Arc::new(ThreadExecutor::new(writer, readers)?), recovered))
}

fn prepare(path: &Path, now: i64) -> Result<Connection, CoreError> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(map_io)?;
    }
    let conn = Connection::open(path).map_err(map_sqlite)?;
    conn.execute_batch("PRAGMA busy_timeout = 5000;").map_err(map_sqlite)?;
    quick_check(&conn)?;
    setup::configure(&conn, Some("WAL"))?;
    if let Err(err) = backup::daily(&conn, path, now) {
        tracing::warn!(code = ?err.code, "daily database backup failed");
    }
    Ok(conn)
}

fn quick_check(conn: &Connection) -> Result<(), CoreError> {
    let text: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    if text.eq_ignore_ascii_case("ok") {
        Ok(())
    } else {
        Err(CoreError::new(
            ErrorCode::Corrupt,
            format!("database check failed: {text}"),
        ))
    }
}
