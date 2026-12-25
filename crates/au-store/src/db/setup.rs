//! Pragmas every connection gets, the schema version check, and applying migrations.

use au_contracts::error::{CoreError, ErrorCode};
use rusqlite::Connection;

use super::error::map_sqlite;
use super::migrate::{MIGRATIONS, apply_migrations};

/// Prepares a writable connection: checks the library version, sets the pragmas, runs
/// migrations, then turns foreign keys on for the rest of its life.
pub(crate) fn configure(conn: &Connection, journal: Option<&str>) -> Result<(), CoreError> {
    check_version(conn)?;
    crate::smart::register(conn).map_err(map_sqlite)?;
    conn.execute_batch("PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = OFF; PRAGMA temp_store = MEMORY;")
        .map_err(map_sqlite)?;
    if let Some(expected) = journal {
        set_journal_mode(conn, expected)?;
    }
    conn.execute_batch("PRAGMA synchronous = NORMAL;").map_err(map_sqlite)?;
    let current: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    let newest = MIGRATIONS
        .iter()
        .map(|migration| i64::from(migration.version))
        .max()
        .unwrap_or(0);
    if current > newest {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "database is newer than this app",
        ));
    }
    apply_migrations(conn, MIGRATIONS).map_err(map_sqlite)?;
    conn.execute_batch("PRAGMA foreign_keys = ON;").map_err(map_sqlite)?;
    Ok(())
}

/// Prepares a read-only connection from the pool.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn configure_reader(conn: &Connection) -> Result<(), CoreError> {
    crate::smart::register(conn).map_err(map_sqlite)?;
    conn.execute_batch(
        "PRAGMA busy_timeout = 5000; PRAGMA foreign_keys = ON; PRAGMA temp_store = MEMORY; PRAGMA synchronous = NORMAL; PRAGMA query_only = ON;",
    )
    .map_err(map_sqlite)?;
    Ok(())
}

fn set_journal_mode(conn: &Connection, expected: &str) -> Result<(), CoreError> {
    let sql = format!("PRAGMA journal_mode = {expected}");
    let actual: String = conn.query_row(&sql, [], |row| row.get(0)).map_err(map_sqlite)?;
    if !actual.eq_ignore_ascii_case(expected) {
        return Err(CoreError::new(
            ErrorCode::Internal,
            format!("journal mode is {actual}, expected {expected}"),
        ));
    }
    Ok(())
}

fn check_version(conn: &Connection) -> Result<(), CoreError> {
    let version: String = conn
        .query_row("SELECT sqlite_version()", [], |row| row.get(0))
        .map_err(map_sqlite)?;
    let mut parts = version.split('.');
    let major: u32 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|part| part.parse().ok()).unwrap_or(0);
    if (major, minor) < (3, 43) {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            format!("SQLite {version} is older than 3.43"),
        ));
    }
    Ok(())
}
