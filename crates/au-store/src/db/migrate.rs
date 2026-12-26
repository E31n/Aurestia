//! The schema files, applied in order and recorded in `user_version`.

use rusqlite::{Connection, Transaction, TransactionBehavior, ffi};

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
        // Another opener may have advanced the schema while we waited for the writer.
        current = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version <= current {
            continue;
        }
        tx.execute_batch(migration.sql)?;
        // Table rebuilds run with enforcement off. Check the result before
        // committing either the new schema or its version number.
        if tx.prepare("PRAGMA foreign_key_check")?.exists([])? {
            return Err(rusqlite::Error::SqliteFailure(
                ffi::Error::new(ffi::SQLITE_CONSTRAINT_FOREIGNKEY),
                Some("migration left a broken foreign key".to_owned()),
            ));
        }
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
        current = version;
    }
    Ok(())
}
