//! Opening, migrating, reading and writing.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::rt::{BoxFut, Runtime};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use self::error::map_sqlite;

#[cfg(not(target_family = "wasm"))]
mod backup;
pub(crate) mod error;
pub(crate) mod executor;
mod migrate;
#[cfg(not(target_family = "wasm"))]
mod native;
pub(crate) mod setup;
#[cfg(not(target_family = "wasm"))]
mod threads;
#[cfg(target_family = "wasm")]
mod web;

pub(crate) use self::executor::Executor;
pub use self::migrate::{MIGRATIONS, Migration, apply_migrations};

/// The database. A copy is cheap and means the same one.
#[derive(Clone)]
pub struct Db {
    inner: Arc<Inner>,
}

struct Inner {
    executor: Arc<dyn Executor>,
    recovered: Option<Recovered>,
}

/// What became of a damaged database. The damaged file still lies beside the new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recovered {
    /// The newest good backup took its place. Whatever changed after `from` is lost.
    Backup { from: UnixMs },
    /// There was no good backup, so everything begins anew.
    Empty,
}

impl fmt::Debug for Db {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Db").finish_non_exhaustive()
    }
}

/// Where the database lives and how many reader connections it keeps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DbConfig {
    pub location: DbLocation,
    pub readers: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DbLocation {
    File(PathBuf),
    Opfs(String),
    Memory,
}

impl Db {
    /// Opens the database and applies pending migrations. A damaged one is replaced, see [`recovered`](Self::recovered).
    #[cfg(not(target_family = "wasm"))]
    pub fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> BoxFut<'static, Result<Db, CoreError>> {
        Box::pin(async move { native::open(cfg, rt) })
    }

    /// Opens the database and applies pending migrations.
    #[cfg(target_family = "wasm")]
    pub fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> BoxFut<'static, Result<Db, CoreError>> {
        Box::pin(async move { web::open(cfg, rt).await })
    }

    pub(crate) fn new(executor: Arc<dyn Executor>, recovered: Option<Recovered>) -> Self {
        Self {
            inner: Arc::new(Inner { executor, recovered }),
        }
    }

    /// Set when the database was damaged and something else took its place just now. The user has to know.
    pub fn recovered(&self) -> Option<Recovered> {
        self.inner.recovered
    }

    /// Runs `f` on a read-only connection.
    pub fn read<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
    ) -> BoxFut<'static, Result<T, CoreError>> {
        let (reply, reply_rx) = tokio::sync::oneshot::channel();
        let job = Box::new(move |conn: &Connection| {
            let _ = reply.send(f(conn).map_err(map_sqlite));
        });
        let sent = self.inner.executor.read(job);
        Box::pin(async move {
            sent?;
            match reply_rx.await {
                Ok(result) => result,
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "the database did not answer")),
            }
        })
    }

    /// Runs `f` inside one immediate write transaction.
    pub fn write<T: Send + 'static>(
        &self,
        label: &'static str,
        f: impl FnOnce(&Transaction) -> rusqlite::Result<T> + Send + 'static,
    ) -> BoxFut<'static, Result<T, CoreError>> {
        let (reply, reply_rx) = tokio::sync::oneshot::channel();
        let job = Box::new(move |conn: &mut Connection| {
            let result = write_transaction(conn, f);
            if let Err(err) = &result {
                tracing::warn!(label = %label, code = ?err.code, "database write failed");
            }
            let _ = reply.send(result);
        });
        let sent = self.inner.executor.write(job);
        Box::pin(async move {
            sent?;
            match reply_rx.await {
                Ok(result) => result,
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "the database did not answer")),
            }
        })
    }

    /// Checks the whole database against SQLite's own integrity rules.
    pub fn integrity(&self) -> BoxFut<'static, Result<(), CoreError>> {
        let check = self.read(|conn| {
            let mut stmt = conn.prepare("PRAGMA integrity_check")?;
            let mut rows = stmt.query([])?;
            let mut problem = None;
            while let Some(row) = rows.next()? {
                let text: String = row.get(0)?;
                if !text.eq_ignore_ascii_case("ok") && problem.is_none() {
                    problem = Some(text);
                }
            }
            Ok(problem)
        });
        Box::pin(async move {
            match check.await? {
                None => Ok(()),
                Some(problem) => Err(CoreError::new(
                    ErrorCode::Corrupt,
                    format!("integrity check: {problem}"),
                )),
            }
        })
    }

    /// Writes a clean copy with `VACUUM INTO`.
    #[cfg(not(target_family = "wasm"))]
    pub fn backup_to(&self, path: impl AsRef<Path>) -> BoxFut<'static, Result<(), CoreError>> {
        let path = path.as_ref().to_path_buf();
        let (reply, reply_rx) = tokio::sync::oneshot::channel();
        let job = Box::new(move |conn: &mut Connection| {
            let _ = reply.send(backup::vacuum_into(conn, &path));
        });
        let sent = self.inner.executor.write(job);
        Box::pin(async move {
            sent?;
            match reply_rx.await {
                Ok(result) => result,
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "the database did not answer")),
            }
        })
    }

    /// Writes a clean copy with `VACUUM INTO`.
    #[cfg(target_family = "wasm")]
    pub fn backup_to(&self, path: impl AsRef<Path>) -> BoxFut<'static, Result<(), CoreError>> {
        let _ = path.as_ref();
        Box::pin(async {
            Err::<(), CoreError>(CoreError::new(
                ErrorCode::Unsupported,
                "backups are not available in the browser",
            ))
        })
    }
}

fn write_transaction<T: Send + 'static>(
    conn: &mut Connection,
    f: impl FnOnce(&Transaction) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, CoreError> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_sqlite)?;
    match f(&tx) {
        Ok(value) => match tx.commit() {
            Ok(()) => Ok(value),
            Err(err) => Err(map_sqlite(err)),
        },
        Err(err) => {
            drop(tx);
            Err(map_sqlite(err))
        }
    }
}
