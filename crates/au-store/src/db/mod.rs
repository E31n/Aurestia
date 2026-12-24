//! Opening, migrating, reading and writing.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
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
    /// Opens the database and applies pending migrations.
    #[cfg(not(target_family = "wasm"))]
    pub fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> BoxFut<'static, Result<Db, CoreError>> {
        Box::pin(async move { native::open(cfg, rt) })
    }

    /// Opens the database and applies pending migrations.
    #[cfg(target_family = "wasm")]
    pub fn open(cfg: DbConfig, rt: Arc<dyn Runtime>) -> BoxFut<'static, Result<Db, CoreError>> {
        Box::pin(async move { web::open(cfg, rt).await })
    }

    pub(crate) fn from_executor(executor: Arc<dyn Executor>) -> Self {
        Self {
            inner: Arc::new(Inner { executor }),
        }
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
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "database reader stopped")),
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
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "database writer stopped")),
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
                Err(_) => Err(CoreError::new(ErrorCode::Internal, "database writer stopped")),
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
