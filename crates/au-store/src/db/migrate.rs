//! The schema files, applied in order and recorded in `user_version`.

use rusqlite::{Connection, Transaction, TransactionBehavior};

/// One `migrations/NNNN_name.sql` file. Applied files never change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Migration {
    pub version: u32,
    pub name: &'static str,
    pub sql: &'static str,
}

/// Every file in `migrations/`, by number. The build script lists them.
pub const MIGRATIONS: &[Migration] = include!(concat!(env!("OUT_DIR"), "/migrations.rs"));

/// Applies each migration newer than `user_version`, one transaction per file.
pub fn apply_migrations(conn: &Connection, migrations: &[Migration]) -> rusqlite::Result<()> {
    let mut ordered = migrations.to_vec();
    ordered.sort_by_key(|migration| migration.version);
    let mut current: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    for migration in ordered {
        let version = i64::from(migration.version);
        if version <= current {
            continue;
        }
        let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
        tx.execute_batch(migration.sql)?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        current = version;
    }
    Ok(())
}
