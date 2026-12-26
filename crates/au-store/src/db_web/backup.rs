//! Keep three dated SQLite images in the same pool. A partial copy is never a recovery candidate.

use std::path::Path;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use rusqlite::{Connection, OpenFlags};
use sqlite_wasm_rs::vfs::VfsFilesManager;
use sqlite_wasm_vfs::sahpool::OpfsSAHPoolUtil;

use super::map_opfs;
use crate::db::Recovered;
use crate::db::error::map_sqlite;

const DAY_MS: i64 = 86_400_000;
const KEEP: usize = 3;

pub(super) fn validate(name: &str) -> Result<(), CoreError> {
    // SQLite interprets empty names, :memory: and URIs specially. Reserve room in sahpool's
    // 499-byte name for the corruption timestamp, collision counter and journal suffix.
    if name.is_empty()
        || name.len() > 440
        || name.contains('\0')
        || name == ":memory:"
        || name.starts_with("file:")
        || name.ends_with("-journal")
        || name.ends_with(".part")
        || name.contains(".backup.")
        || name.contains(".corrupt.")
    {
        return Err(CoreError::new(ErrorCode::InvalidInput, "invalid browser database name"));
    }
    Ok(())
}

pub(crate) fn vacuum_into(conn: &Connection, to: &Path) -> Result<(), CoreError> {
    if conn.path().is_none_or(str::is_empty) {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "backup requires an OPFS database",
        ));
    }
    let name = to
        .to_str()
        .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "invalid browser backup name"))?;
    validate(name)?;
    if conn.path() == Some(name) {
        return Err(CoreError::new(
            ErrorCode::Conflict,
            "backup would overwrite the open database",
        ));
    }
    copy(conn, name)
}

fn copy(conn: &Connection, name: &str) -> Result<(), CoreError> {
    conn.execute("VACUUM INTO ?1", [name]).map_err(map_sqlite)?;
    Ok(())
}

fn backups(pool: &OpfsSAHPoolUtil, name: &str) -> Result<Vec<(UnixMs, String)>, CoreError> {
    let prefix = format!("{name}.backup.");
    let mut files: Vec<_> = pool
        .names()
        .map_err(map_opfs)?
        .into_iter()
        .filter_map(|file| {
            let from = file.strip_prefix(&prefix)?.parse::<UnixMs>().ok()?;
            Some((from, file))
        })
        .collect();
    files.sort_unstable_by_key(|(from, _)| *from);
    Ok(files)
}

fn remove(pool: &OpfsSAHPoolUtil, name: &str) -> Result<(), CoreError> {
    pool.remove(&format!("{name}-journal")).map_err(map_opfs)?;
    pool.remove(name).map_err(map_opfs)?;
    Ok(())
}

// VACUUM INTO uses a second file, never a second connection to the live database.
fn publish(pool: &OpfsSAHPoolUtil, conn: &Connection, name: &str, to: &str) -> Result<(), CoreError> {
    let part = format!("{name}.part");
    remove(pool, &part)?;
    if let Err(err) = copy(conn, &part) {
        let _ = remove(pool, &part);
        return Err(err);
    }
    pool.remove(&format!("{part}-journal")).map_err(map_opfs)?;
    pool.rename(&part, to).map_err(map_opfs)
}

pub(super) fn daily(pool: &OpfsSAHPoolUtil, conn: &Connection, name: &str, now: UnixMs) -> Result<(), CoreError> {
    let mut files = backups(pool, name)?;
    if files.last().is_none_or(|(from, _)| now.saturating_sub(*from) >= DAY_MS) {
        let target = format!("{name}.backup.{now}");
        publish(pool, conn, name, &target)?;
        files.push((now, target));
    }
    for (_, old) in files.iter().rev().skip(KEEP) {
        remove(pool, old)?;
    }
    Ok(())
}

fn move_aside(pool: &OpfsSAHPoolUtil, name: &str, now: UnixMs) -> Result<(), CoreError> {
    let mut target = format!("{name}.corrupt.{now}");
    let mut suffix = 0_u32;
    while pool.contains(&target).map_err(map_opfs)? || pool.contains(&format!("{target}-journal")).map_err(map_opfs)? {
        suffix += 1;
        target = format!("{name}.corrupt.{now}.{suffix}");
    }
    let journal = format!("{name}-journal");
    if pool.contains(&journal).map_err(map_opfs)? {
        pool.rename(&journal, &format!("{target}-journal")).map_err(map_opfs)?;
    }
    pool.rename(name, &target).map_err(map_opfs)
}

pub(super) fn recover(pool: &OpfsSAHPoolUtil, name: &str, now: UnixMs) -> Result<Recovered, CoreError> {
    if pool.contains(name).map_err(map_opfs)? {
        move_aside(pool, name, now)?;
    }
    for (from, file) in backups(pool, name)?.into_iter().rev() {
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let checked = Connection::open_with_flags(file, flags).and_then(|conn| {
            let text: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
            Ok((conn, text))
        });
        let conn = match checked.map_err(map_sqlite) {
            Ok((conn, text)) if text.eq_ignore_ascii_case("ok") => conn,
            Ok(_) => continue,
            Err(err) if err.code == ErrorCode::Corrupt => continue,
            Err(err) => return Err(err),
        };
        publish(pool, &conn, name, name)?;
        return Ok(Recovered::Backup { from });
    }
    Ok(Recovered::Empty)
}

// Death between moving aside a damaged file and publishing its replacement leaves the main name free.
// In that case resume restoration before SQLITE_OPEN_CREATE can turn it into a healthy empty database.
pub(super) fn interrupted(pool: &OpfsSAHPoolUtil, name: &str) -> Result<bool, CoreError> {
    if pool.contains(name).map_err(map_opfs)? {
        return Ok(false);
    }
    let prefix = format!("{name}.corrupt.");
    Ok(pool
        .names()
        .map_err(map_opfs)?
        .iter()
        .any(|file| file.starts_with(&prefix)))
}
