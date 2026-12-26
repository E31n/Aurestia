//! Where queries run. Native threads live in the `threads` module; the browser and in-memory
//! databases use [`DirectExecutor`].

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, PoisonError};

use au_contracts::error::CoreError;
use rusqlite::Connection;

pub(crate) type ReadJob = Box<dyn FnOnce(&Connection) + Send + 'static>;
pub(crate) type WriteJob = Box<dyn FnOnce(&mut Connection) + Send + 'static>;

/// One job at a time on a connection, or queued to the threads behind it.
pub(crate) trait Executor: Send + Sync {
    fn read(&self, job: ReadJob) -> Result<(), CoreError>;
    fn write(&self, job: WriteJob) -> Result<(), CoreError>;
}

/// One connection used on the calling thread: the whole browser database and native `Memory`.
pub(crate) struct DirectExecutor {
    conn: Mutex<Connection>,
}

impl DirectExecutor {
    pub(crate) fn new(conn: Connection) -> Self {
        Self { conn: Mutex::new(conn) }
    }
}

impl Executor for DirectExecutor {
    fn read(&self, job: ReadJob) -> Result<(), CoreError> {
        let conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        // As on a worker thread, dropping the reply reports Internal to the caller.
        let _ = catch_unwind(AssertUnwindSafe(|| job(&conn)));
        Ok(())
    }

    fn write(&self, job: WriteJob) -> Result<(), CoreError> {
        let mut conn = self.conn.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = catch_unwind(AssertUnwindSafe(|| job(&mut conn)));
        Ok(())
    }
}
