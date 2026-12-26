//! The shared database core and its schema.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::ffi::OsStr;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::Runtime;
use au_store::db::{Db, DbConfig, DbLocation, MIGRATIONS, Migration, Recovered, apply_migrations};
use au_testkit::FakeRuntime;
use rusqlite::{Connection, OptionalExtension};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn file_cfg(path: &Path) -> DbConfig {
    DbConfig {
        location: DbLocation::File(path.to_path_buf()),
        readers: 4,
    }
}

async fn open_file(path: &Path, rt: Arc<dyn Runtime>) -> Result<Db, CoreError> {
    Db::open(file_cfg(path), rt).await
}

async fn settings_get(db: &Db, key: &'static str) -> Option<String> {
    db.read(move |conn| {
        conn.query_row("SELECT value_json FROM settings WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .optional()
    })
    .await
    .unwrap()
}

fn settings_get_sync(conn: &Connection, key: &str) -> Option<String> {
    conn.query_row("SELECT value_json FROM settings WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
    .unwrap()
}

fn table_columns(conn: &Connection, table: &str) -> Vec<(String, String, i64, Option<String>, i64)> {
    let pragma = format!("PRAGMA table_info(\"{}\")", table.replace('"', "\"\""));
    let mut stmt = conn.prepare(&pragma).unwrap();
    stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, i64>(3)?,
            row.get::<_, Option<String>>(4)?,
            row.get::<_, i64>(5)?,
        ))
    })
    .unwrap()
    .collect::<rusqlite::Result<Vec<_>>>()
    .unwrap()
}

fn user_version(conn: &Connection) -> i64 {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0)).unwrap()
}

#[tokio::test]
async fn migrates_from_empty_and_is_idempotent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("music.db");
    let clock = FakeRuntime::new();
    let newest = MIGRATIONS
        .iter()
        .map(|migration| i64::from(migration.version))
        .max()
        .unwrap_or(0);
    for _ in 0..2 {
        let db = open_file(&path, clock.clone()).await.unwrap();
        let version: i64 = db
            .read(|conn| conn.query_row("PRAGMA user_version", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(version, newest);
        drop(db);
    }
}

#[test]
fn orphaned_rows_roll_back_the_migration_with_enforcement_off() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; CREATE TABLE parent(id INTEGER PRIMARY KEY);")
        .unwrap();
    let migration = Migration {
        version: 1,
        name: "orphan",
        sql: "CREATE TABLE child(ref_id INTEGER REFERENCES parent(id)); INSERT INTO child VALUES(1);",
    };
    let error = apply_migrations(&conn, &[migration]).unwrap_err();
    assert!(error.to_string().contains("foreign key"));
    assert_eq!(user_version(&conn), 0);
    assert!(table_columns(&conn, "child").is_empty());
}

#[test]
fn failed_migration_changes_nothing() {
    let conn = Connection::open_in_memory().unwrap();
    apply_migrations(&conn, MIGRATIONS).unwrap();
    conn.execute("INSERT INTO settings(key, value_json) VALUES ('keep', '1')", [])
        .unwrap();
    let before = user_version(&conn);
    let settings_columns = table_columns(&conn, "settings");
    let queue_columns = table_columns(&conn, "queues");
    let next = MIGRATIONS.iter().map(|migration| migration.version).max().unwrap_or(0) + 1;
    let mut list = MIGRATIONS.to_vec();
    list.push(Migration {
        version: next,
        name: "broken",
        sql: "ALTER TABLE queues ADD COLUMN broken_column TEXT; INSERT INTO settings(key, value_json) VALUES ('broken', '1'); THIS IS NOT SQL;",
    });
    let err = apply_migrations(&conn, &list).unwrap_err();
    assert!(
        err.to_string().contains("THIS"),
        "it fails at its last statement: {err}"
    );
    assert_eq!(user_version(&conn), before);
    assert_eq!(settings_get_sync(&conn, "keep").as_deref(), Some("1"));
    assert_eq!(settings_get_sync(&conn, "broken"), None);
    assert_eq!(table_columns(&conn, "settings"), settings_columns);
    assert_eq!(table_columns(&conn, "queues"), queue_columns);
}

async fn read_many(db: Db, count: usize) -> usize {
    for _ in 0..count {
        let rows: i64 = db
            .read(|conn| conn.query_row("SELECT count(*) FROM settings", [], |row| row.get(0)))
            .await
            .unwrap();
        assert_eq!(rows, 0);
    }
    count
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn readers_do_not_block_on_writer() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_file(&dir.path().join("readers.db"), FakeRuntime::new())
        .await
        .unwrap();
    let (begun_tx, begun_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let writer_done = Arc::new(AtomicBool::new(false));
    let flag = writer_done.clone();
    let writer = db.write::<()>("slow-write", move |tx| {
        tx.execute("INSERT INTO settings(key, value_json) VALUES ('slow', '1')", [])?;
        let _ = begun_tx.send(());
        std::thread::sleep(Duration::from_millis(200));
        let _ = release_rx.recv_timeout(Duration::from_secs(10));
        flag.store(true, Ordering::SeqCst);
        Ok(())
    });
    let readers = async {
        begun_rx.await.unwrap();
        let (a, b, c, d) = tokio::join!(
            read_many(db.clone(), 250),
            read_many(db.clone(), 250),
            read_many(db.clone(), 250),
            read_many(db.clone(), 250)
        );
        assert_eq!(a + b + c + d, 1_000);
        assert!(!writer_done.load(Ordering::SeqCst), "readers waited for the writer");
        let _ = release_tx.send(());
    };
    let (written, _) = tokio::join!(writer, readers);
    written.unwrap();
}

#[tokio::test]
async fn kill_during_write_keeps_last_commit() {
    if let Some(path) = std::env::var_os("AU_DB_KILL_CHILD") {
        kill_child(PathBuf::from(path)).await;
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("kill.db");
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe.as_os_str())
        .args([
            "--exact",
            "kill_during_write_keeps_last_commit",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("AU_DB_KILL_CHILD", path.as_os_str())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    loop {
        line.clear();
        let read = reader.read_line(&mut line).unwrap();
        assert!(read > 0, "child exited before the long write began");
        if line.contains("mid-write") {
            break;
        }
    }
    child.kill().unwrap();
    let status = child.wait().unwrap();
    assert!(!status.success());

    let db = open_file(&path, FakeRuntime::new()).await.unwrap();
    db.integrity().await.unwrap();
    let committed: i64 = db
        .read(|conn| {
            conn.query_row(
                "SELECT count(*) FROM settings WHERE key LIKE 'committed-%'",
                [],
                |row| row.get(0),
            )
        })
        .await
        .unwrap();
    assert_eq!(committed, 50);
    let partial: i64 = db
        .read(|conn| {
            conn.query_row("SELECT count(*) FROM settings WHERE key LIKE 'partial-%'", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    assert_eq!(partial, 0);
}

async fn kill_child(path: PathBuf) {
    let db = open_file(&path, FakeRuntime::new()).await.unwrap();
    db.write::<()>("child-commit", |tx| {
        for index in 0..50 {
            tx.execute(
                "INSERT INTO settings(key, value_json) VALUES (?1, '1')",
                [format!("committed-{index}")],
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();
    let _ = db
        .write::<()>("child-batch", |tx| {
            for index in 0..100 {
                tx.execute(
                    "INSERT INTO settings(key, value_json) VALUES (?1, '1')",
                    [format!("partial-{index}")],
                )?;
            }
            let mut out = std::io::stdout();
            let _ = out.write_all(b"mid-write\n");
            let _ = out.flush();
            for index in 100..20_000 {
                tx.execute(
                    "INSERT INTO settings(key, value_json) VALUES (?1, '1')",
                    [format!("partial-{index}")],
                )?;
                if index % 100 == 0 {
                    std::thread::sleep(Duration::from_millis(1));
                }
            }
            std::thread::sleep(Duration::from_secs(60));
            Ok(())
        })
        .await;
}

fn backups(dir: &Path, db_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{db_name}.backup.");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name()
                .and_then(OsStr::to_str)
                .is_some_and(|name| name.starts_with(&prefix))
        })
        .collect();
    files.sort();
    files
}

#[tokio::test]
async fn empty_backup_does_not_hide_the_last_good_copy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let clock = FakeRuntime::new();
    drop(open_file(&path, clock.clone()).await.unwrap());
    std::fs::write(
        dir.path().join(format!("library.db.backup.{}", au_testkit::START + 1)),
        [],
    )
    .unwrap();
    std::fs::write(&path, [0xa5; 4096]).unwrap();
    let db = open_file(&path, clock).await.unwrap();
    assert_eq!(
        db.recovered(),
        Some(Recovered::Backup {
            from: au_testkit::START
        })
    );
}

#[tokio::test]
async fn failed_restore_keeps_the_original_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let clock = FakeRuntime::new();
    drop(open_file(&path, clock.clone()).await.unwrap());
    let damaged = [0xa5; 4096];
    std::fs::write(&path, damaged).unwrap();
    let part = dir
        .path()
        .join(format!("library.db.restore.{}.part", au_testkit::START));
    std::fs::create_dir(&part).unwrap();
    assert!(open_file(&path, clock.clone()).await.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), damaged);
    clock.advance_ms(1);
    let db = open_file(&path, clock).await.unwrap();
    assert_eq!(
        db.recovered(),
        Some(Recovered::Backup {
            from: au_testkit::START
        })
    );
}

#[tokio::test]
async fn corrupt_file_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.db");
    let clock = FakeRuntime::new();
    let db = open_file(&path, clock.clone()).await.unwrap();
    db.write::<()>("seed", |tx| {
        tx.execute("INSERT INTO settings(key, value_json) VALUES ('mark', '1')", [])?;
        Ok(())
    })
    .await
    .unwrap();
    drop(db);
    for value in ["2", "3", "4"] {
        clock.advance_ms(DAY_MS);
        let db = open_file(&path, clock.clone()).await.unwrap();
        db.write::<()>("mark", move |tx| {
            tx.execute("UPDATE settings SET value_json = ?1 WHERE key = 'mark'", [value])?;
            Ok(())
        })
        .await
        .unwrap();
        drop(db);
    }
    let mut files = backups(dir.path(), "library.db");
    assert_eq!(files.len(), 3);
    let newest = files.pop().unwrap();
    std::fs::write(&newest, b"damaged backup").unwrap();
    let damaged = [0xA5u8; 4096];
    std::fs::write(&path, &damaged[..]).unwrap();

    let db = open_file(&path, clock.clone()).await.unwrap();
    let from = i64::try_from(2 * DAY_MS).unwrap() + au_testkit::START;
    assert_eq!(
        db.recovered(),
        Some(Recovered::Backup { from }),
        "the newest one that is good"
    );
    let moved: Vec<PathBuf> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.file_name().and_then(OsStr::to_str).is_some_and(|name| {
                name.starts_with("library.db.corrupt.") && !name.ends_with("-wal") && !name.ends_with("-shm")
            })
        })
        .collect();
    assert_eq!(moved.len(), 1);
    assert_eq!(std::fs::read(&moved[0]).unwrap(), damaged.to_vec());
    db.integrity().await.unwrap();
    let mark = settings_get(&db, "mark").await;
    assert_eq!(mark.as_deref(), Some("2"));

    let copy = dir.path().join("manual.copy");
    db.backup_to(copy.as_path()).await.unwrap();
    let copied = Connection::open(copy.as_path()).unwrap();
    let copied_mark: String = copied
        .query_row("SELECT value_json FROM settings WHERE key = 'mark'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(copied_mark, "2");

    drop(db);
    let db = open_file(&path, clock.clone()).await.unwrap();
    assert_eq!(db.recovered(), None, "told once");
    drop(db);
    for file in backups(dir.path(), "library.db") {
        std::fs::write(file, b"damaged backup").unwrap();
    }
    std::fs::write(&path, &damaged[..]).unwrap();
    let db = open_file(&path, clock).await.unwrap();
    assert_eq!(db.recovered(), Some(Recovered::Empty));
    assert_eq!(settings_get(&db, "mark").await, None);
}

#[tokio::test]
async fn closing_leaves_one_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one.db");
    for _ in 0..20 {
        let db = open_file(&path, FakeRuntime::new()).await.unwrap();
        assert_eq!(read_many(db.clone(), 8).await, 8, "every reader has the file open");
        db.write::<()>("touch", |tx| tx.execute_batch("UPDATE queues SET sort = sort + 1;"))
            .await
            .unwrap();
        drop(db);
        for beside in ["one.db-wal", "one.db-shm"] {
            assert!(!dir.path().join(beside).exists(), "{beside} is left");
        }
    }
}

#[tokio::test]
async fn panic_stays_with_the_one_who_asked() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_file(&dir.path().join("panic.db"), FakeRuntime::new())
        .await
        .unwrap();
    check_panic_isolation(db).await;
}

#[tokio::test]
async fn memory_jobs_also_isolate_panics() {
    let cfg = DbConfig {
        location: DbLocation::Memory,
        readers: 0,
    };
    check_panic_isolation(Db::open(cfg, FakeRuntime::new()).await.unwrap()).await;
}

async fn check_panic_isolation(db: Db) {
    let broken = db.write::<()>("panics", |tx| {
        tx.execute("INSERT INTO settings(key, value_json) VALUES ('half', '1')", [])?;
        panic!("on purpose")
    });
    assert_eq!(broken.await.unwrap_err().code, ErrorCode::Internal);
    for _ in 0..4 {
        let broken = db.read::<()>(|_| panic!("on purpose"));
        assert_eq!(broken.await.unwrap_err().code, ErrorCode::Internal);
    }
    db.write::<()>("goes on", |tx| {
        tx.execute("INSERT INTO settings(key, value_json) VALUES ('whole', '1')", [])?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(settings_get(&db, "half").await, None, "rolled back");
    assert_eq!(settings_get(&db, "whole").await.as_deref(), Some("1"));
}

#[tokio::test]
async fn journal_mode_is_read_back() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_file(&dir.path().join("wal.db"), FakeRuntime::new()).await.unwrap();
    let (mode, sync, foreign_keys, temp, busy): (String, i64, i64, i64, i64) = db
        .read(|conn| {
            Ok((
                conn.query_row("PRAGMA journal_mode", [], |row| row.get::<_, String>(0))?,
                conn.query_row("PRAGMA synchronous", [], |row| row.get::<_, i64>(0))?,
                conn.query_row("PRAGMA foreign_keys", [], |row| row.get::<_, i64>(0))?,
                conn.query_row("PRAGMA temp_store", [], |row| row.get::<_, i64>(0))?,
                conn.query_row("PRAGMA busy_timeout", [], |row| row.get::<_, i64>(0))?,
            ))
        })
        .await
        .unwrap();
    assert_eq!(mode.to_ascii_lowercase(), "wal");
    assert_eq!(sync, 1);
    assert_eq!(foreign_keys, 1);
    assert_eq!(temp, 2);
    assert_eq!(busy, 5000);
}

#[tokio::test]
async fn sqlite_is_new_enough() {
    let dir = tempfile::tempdir().unwrap();
    let db = open_file(&dir.path().join("version.db"), FakeRuntime::new())
        .await
        .unwrap();
    let version: String = db
        .read(|conn| conn.query_row("SELECT sqlite_version()", [], |row| row.get(0)))
        .await
        .unwrap();
    let mut parts = version.split('.');
    let major: u32 = parts.next().unwrap().parse().unwrap();
    let minor: u32 = parts.next().unwrap().parse().unwrap();
    assert!((major, minor) >= (3, 43), "SQLite {version}");
    assert!(rusqlite::version_number() >= 3_043_000);
}

fn describe(conn: &Connection) -> Vec<String> {
    let mut lines = Vec::new();
    {
        let mut stmt = conn
            .prepare(
                "SELECT type, name, tbl_name, coalesce(sql, '') FROM sqlite_master WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name",
            )
            .unwrap();
        let objects = stmt
            .query_map([], |row| {
                Ok(format!(
                    "object:{}:{}:{}:{}",
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        lines.extend(objects);
    }
    let tables: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
            .unwrap();
        stmt.query_map([], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
    };
    for table in &tables {
        let pragma = format!("PRAGMA table_info(\"{}\")", table.replace('"', "\"\""));
        let mut stmt = conn.prepare(&pragma).unwrap();
        let columns = stmt
            .query_map([], |row| {
                Ok(format!(
                    "column:{table}:{}:{}:{}:{}:{}:{}",
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                    row.get::<_, i64>(5)?
                ))
            })
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
        lines.extend(columns);
    }
    let mut table_list: Vec<String> = {
        let mut stmt = conn.prepare("PRAGMA table_list").unwrap();
        stmt.query_map([], |row| {
            Ok(format!(
                "table:{}:{}:{}:{}:{}:{}",
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?
            ))
        })
        .unwrap()
        .collect::<rusqlite::Result<Vec<_>>>()
        .unwrap()
    };
    table_list.retain(|line| !line.contains(":sqlite_"));
    table_list.sort();
    lines.extend(table_list);
    lines
}

#[tokio::test]
async fn schema_matches_contract() {
    let doc = include_str!("../../../plan/contracts/05-store.md").replace("\r\n", "\n");
    let (_, after) = doc.split_once("```sql\n").expect("sql block");
    let (contract, _) = after.split_once("\n```").expect("closing fence");
    let core = MIGRATIONS
        .iter()
        .find(|migration| migration.version == 1)
        .expect("migration 0001");
    assert_eq!(
        core.sql.trim_end(),
        contract.trim_end(),
        "0001_core.sql is the contract block"
    );

    let actual = Connection::open_in_memory().unwrap();
    apply_migrations(&actual, &[*core]).unwrap();
    let expected = Connection::open_in_memory().unwrap();
    expected.execute_batch(contract).unwrap();
    assert_eq!(describe(&actual), describe(&expected));
}

#[test]
fn ids_never_come_back() {
    let conn = Connection::open_in_memory().unwrap();
    apply_migrations(&conn, MIGRATIONS).unwrap();
    let inserts = [
        (
            "sources",
            "INSERT INTO sources(kind, name, created_at) VALUES ('local', 's', 0)",
        ),
        (
            "covers",
            "INSERT INTO covers(source_id, cover_key) SELECT max(id), 'c' FROM sources",
        ),
        (
            "artists",
            "INSERT INTO artists(name, sort_name, match_key) VALUES ('a', 'a', 'a')",
        ),
        (
            "albums",
            "INSERT INTO albums(title, sort_title, match_key, added_at) VALUES ('t', 't', 'a', 0)",
        ),
        (
            "tracks",
            "INSERT INTO tracks(title, sort_title, duration_ms, match_key, added_at) VALUES ('t', 't', 1000, 'k', 0)",
        ),
        (
            "track_versions",
            "INSERT INTO track_versions(track_id, source_id, item, title, duration_ms, meta_json, codec, joined) SELECT max(tracks.id), max(sources.id), 'i', 't', 1000, '{}', 'flac', 1 FROM tracks, sources",
        ),
        (
            "bookmarks",
            "INSERT INTO bookmarks(track_id, start_ms, label, created_at) SELECT max(id), 0, 'l', 0 FROM tracks",
        ),
        (
            "playlists",
            "INSERT INTO playlists(name, kind, updated_at) VALUES ('p', 'manual', 0)",
        ),
        (
            "queues",
            "INSERT INTO queues(name, icon, sort, updated_at) VALUES ('q', 'i', 0, 0)",
        ),
        (
            "outbox",
            "INSERT INTO outbox(lane, payload_json, next_attempt_at, created_at) VALUES ('l', '{}', 0, 0)",
        ),
        (
            "home_presets",
            "INSERT INTO home_presets(name, doc_json, updated_at) VALUES ('p', '{}', 0)",
        ),
        (
            "eq_profiles",
            "INSERT INTO eq_profiles(name, origin, curve_json) VALUES ('e', 'user', '{}')",
        ),
    ];
    for (table, insert) in inserts {
        let first = insert_id(&conn, insert);
        conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [first])
            .unwrap();
        let second = insert_id(&conn, insert);
        assert!(second > first, "{table}: id {second} did not pass {first}");
    }
}

fn insert_id(conn: &Connection, sql: &str) -> i64 {
    conn.execute(sql, []).unwrap();
    conn.last_insert_rowid()
}
