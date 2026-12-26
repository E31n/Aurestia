//! `VACUUM INTO` backups: daily, three kept, and restoring the newest good one after corruption.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use rusqlite::{Connection, OpenFlags};

use super::Recovered;
use super::error::{map_io, map_sqlite};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
const KEEP: usize = 3;

pub(super) fn vacuum_into(conn: &Connection, to: &Path) -> Result<(), CoreError> {
    let dest = to
        .to_str()
        .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "backup path is not valid UTF-8"))?;
    conn.execute("VACUUM INTO ?1", [dest]).map_err(map_sqlite)?;
    Ok(())
}

/// Writes a new backup when the newest one is a day old, and prunes old ones.
pub(super) fn daily(conn: &Connection, path: &Path, now: UnixMs) -> Result<(), CoreError> {
    let existing = backups(path);
    let due = match existing.last() {
        Some((latest, _)) => now.saturating_sub(*latest) >= DAY_MS,
        None => true,
    };
    if due {
        let target = backup_path(path, now);
        let part = with_suffix(&target, ".part");
        let _ = fs::remove_file(&part);
        if let Err(err) = vacuum_into(conn, &part) {
            let _ = fs::remove_file(&part);
            return Err(err);
        }
        if let Err(err) = fs::rename(&part, &target) {
            let _ = fs::remove_file(&part);
            return Err(map_io(err));
        }
        prune(path);
    }
    Ok(())
}

/// Moves the damaged file and its sidecars aside and copies the newest good backup back.
pub(super) fn recover(path: &Path, now: UnixMs) -> Result<Recovered, CoreError> {
    for (from, candidate) in backups(path).into_iter().rev() {
        if !is_good(&candidate) {
            continue;
        }
        // Finish the copy before disturbing the live file. A full disk must
        // leave the next open able to retry recovery, not open an empty DB.
        let part = with_suffix(path, &format!(".restore.{now}.part"));
        let mut input = fs::File::open(candidate).map_err(map_io)?;
        let mut output = fs::File::create_new(&part).map_err(map_io)?;
        let copied = std::io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
        drop(output);
        let result = copied
            .map_err(map_io)
            .and_then(|()| move_aside(path, now))
            .and_then(|()| fs::rename(&part, path).map_err(map_io));
        if let Err(error) = result {
            let _ = fs::remove_file(&part);
            return Err(error);
        }
        return Ok(Recovered::Backup { from });
    }
    move_aside(path, now)?;
    Ok(Recovered::Empty)
}

fn backup_path(path: &Path, stamp: UnixMs) -> PathBuf {
    with_suffix(path, &format!(".backup.{stamp}"))
}

fn backups(path: &Path) -> Vec<(UnixMs, PathBuf)> {
    let Some(file) = path.file_name().and_then(OsStr::to_str) else {
        return Vec::new();
    };
    let prefix = format!("{file}.backup.");
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(parent_dir(path)) else {
        return found;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(stamp) = name
            .strip_prefix(prefix.as_str())
            .and_then(|text| text.parse::<i64>().ok())
        else {
            continue;
        };
        found.push((stamp, entry.path()));
    }
    found.sort_by_key(|(stamp, _)| *stamp);
    found
}

fn prune(path: &Path) {
    let mut existing = backups(path);
    while existing.len() > KEEP {
        let (_, old) = existing.remove(0);
        if fs::remove_file(&old).is_err() {
            tracing::warn!("could not remove an old database backup");
        }
    }
}

fn move_aside(path: &Path, now: UnixMs) -> Result<(), CoreError> {
    let Some(file) = path.file_name().and_then(OsStr::to_str) else {
        return Ok(());
    };
    let dir = parent_dir(path);
    let moved = if path.exists() {
        let mut target = dir.join(format!("{file}.corrupt.{now}"));
        let mut n = 1;
        while target.exists() {
            target = dir.join(format!("{file}.corrupt.{now}.{n}"));
            n += 1;
        }
        fs::rename(path, &target).map_err(map_io)?;
        Some(target)
    } else {
        None
    };
    for suffix in ["-wal", "-shm"] {
        let from = with_suffix(path, suffix);
        if !from.exists() {
            continue;
        }
        let result = match &moved {
            Some(target) => fs::rename(&from, with_suffix(target, suffix)),
            None => fs::remove_file(&from),
        };
        result.map_err(map_io)?;
    }
    Ok(())
}

fn is_good(path: &Path) -> bool {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = Connection::open_with_flags(path, flags) else {
        return false;
    };
    // SQLite also considers a zero-byte file a healthy empty database.
    if conn.prepare("SELECT key, value_json FROM settings LIMIT 0").is_err() {
        return false;
    }
    let Ok(mut stmt) = conn.prepare("PRAGMA integrity_check") else {
        return false;
    };
    let Ok(mut rows) = stmt.query([]) else {
        return false;
    };
    let first: Option<String> = match rows.next() {
        Ok(Some(row)) => row.get(0).ok(),
        _ => None,
    };
    matches!(first.as_deref(), Some(text) if text.eq_ignore_ascii_case("ok"))
}

fn parent_dir(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(OsStr::to_os_string).unwrap_or_default();
    name.push(suffix);
    let file = PathBuf::from(name);
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(file),
        _ => file,
    }
}
