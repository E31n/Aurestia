//! The native executor: one writer thread and a small pool of reader threads.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::{Builder, JoinHandle, current};

use au_contracts::error::{CoreError, ErrorCode};
use rusqlite::Connection;

use super::error::map_io;
use super::executor::{Executor, ReadJob, WriteJob};

pub(crate) struct ThreadExecutor {
    // Dropped in this order. The writer goes last and alone: only the last connection brings what is in the WAL into
    // the file and removes it. When all leave at once, none of them is the last.
    readers: Vec<Worker<ReadJob>>,
    writer: Worker<WriteJob>,
    next_reader: AtomicUsize,
}

impl ThreadExecutor {
    pub(crate) fn new(writer: Connection, readers: Vec<Connection>) -> Result<Self, CoreError> {
        let readers = readers
            .into_iter()
            .map(|conn| Worker::new("au-store-reader", conn, |job: ReadJob, conn| job(conn)))
            .collect::<Result<_, _>>()?;
        Ok(Self {
            readers,
            writer: Worker::new("au-store-writer", writer, |job: WriteJob, conn| job(conn))?,
            next_reader: AtomicUsize::new(0),
        })
    }
}

impl Executor for ThreadExecutor {
    fn read(&self, job: ReadJob) -> Result<(), CoreError> {
        let index = self.next_reader.fetch_add(1, Ordering::Relaxed) % self.readers.len().max(1);
        self.readers.get(index).ok_or_else(stopped)?.send(job)
    }

    fn write(&self, job: WriteJob) -> Result<(), CoreError> {
        self.writer.send(job)
    }
}

/// A thread with a connection of its own. Dropping it waits until everything it was given is done.
struct Worker<J> {
    jobs: Option<Sender<J>>,
    thread: Option<JoinHandle<()>>,
}

impl<J: Send + 'static> Worker<J> {
    fn new(name: &str, mut conn: Connection, run: fn(J, &mut Connection)) -> Result<Self, CoreError> {
        let (jobs, waiting) = channel::<J>();
        let thread = Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                for job in waiting {
                    // A panic is the trouble of the one who asked: their answer never comes. A transaction rolls back.
                    let _ = catch_unwind(AssertUnwindSafe(|| run(job, &mut conn)));
                }
            })
            .map_err(map_io)?;
        Ok(Self {
            jobs: Some(jobs),
            thread: Some(thread),
        })
    }

    fn send(&self, job: J) -> Result<(), CoreError> {
        let jobs = self.jobs.as_ref().ok_or_else(stopped)?;
        jobs.send(job).map_err(|_| stopped())
    }
}

impl<J> Drop for Worker<J> {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take()
            && thread.thread().id() != current().id()
        {
            let _ = thread.join();
        }
    }
}

fn stopped() -> CoreError {
    CoreError::new(ErrorCode::Internal, "the database has stopped")
}
