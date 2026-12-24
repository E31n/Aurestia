//! The native executor: one writer thread and a small pool of reader threads.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread::{Builder, JoinHandle, current};

use au_contracts::error::{CoreError, ErrorCode};
use rusqlite::Connection;

use super::executor::{Executor, ReadJob, WriteJob};

pub(crate) struct ThreadExecutor {
    writer: Mutex<Option<Sender<WriteJob>>>,
    readers: Mutex<Vec<Sender<ReadJob>>>,
    next_reader: AtomicUsize,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

impl ThreadExecutor {
    pub(crate) fn new(writer: Connection, readers: Vec<Connection>) -> Result<Self, CoreError> {
        let executor = Self {
            writer: Mutex::new(None),
            readers: Mutex::new(Vec::with_capacity(readers.len())),
            next_reader: AtomicUsize::new(0),
            handles: Mutex::new(Vec::with_capacity(readers.len() + 1)),
        };
        let (writer_tx, writer_rx) = channel::<WriteJob>();
        let writer_handle = Builder::new()
            .name("au-store-writer".to_owned())
            .spawn(move || writer_loop(writer, writer_rx))
            .map_err(spawn_error)?;
        *executor.writer.lock().unwrap_or_else(PoisonError::into_inner) = Some(writer_tx);
        executor
            .handles
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(writer_handle);
        for reader in readers {
            let (reader_tx, reader_rx) = channel::<ReadJob>();
            let reader_handle = Builder::new()
                .name("au-store-reader".to_owned())
                .spawn(move || reader_loop(reader, reader_rx))
                .map_err(spawn_error)?;
            executor
                .readers
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(reader_tx);
            executor
                .handles
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(reader_handle);
        }
        Ok(executor)
    }
}

impl Executor for ThreadExecutor {
    fn read(&self, job: ReadJob) -> Result<(), CoreError> {
        let readers = self.readers.lock().unwrap_or_else(PoisonError::into_inner);
        if readers.is_empty() {
            return Err(CoreError::new(ErrorCode::Internal, "no database readers"));
        }
        let index = self.next_reader.fetch_add(1, Ordering::Relaxed) % readers.len();
        readers[index]
            .send(job)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "database reader stopped"))
    }

    fn write(&self, job: WriteJob) -> Result<(), CoreError> {
        let writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        writer
            .as_ref()
            .ok_or_else(|| CoreError::new(ErrorCode::Internal, "database writer stopped"))?
            .send(job)
            .map_err(|_| CoreError::new(ErrorCode::Internal, "database writer stopped"))
    }
}

impl Drop for ThreadExecutor {
    fn drop(&mut self) {
        self.writer.get_mut().unwrap_or_else(PoisonError::into_inner).take();
        self.readers.get_mut().unwrap_or_else(PoisonError::into_inner).clear();
        let handles = std::mem::take(self.handles.get_mut().unwrap_or_else(PoisonError::into_inner));
        let here = current().id();
        for handle in handles {
            if handle.thread().id() != here {
                let _ = handle.join();
            }
        }
    }
}

fn reader_loop(conn: Connection, jobs: Receiver<ReadJob>) {
    while let Ok(job) = jobs.recv() {
        job(&conn);
    }
}

fn writer_loop(mut conn: Connection, jobs: Receiver<WriteJob>) {
    while let Ok(job) = jobs.recv() {
        job(&mut conn);
    }
}

fn spawn_error(err: std::io::Error) -> CoreError {
    CoreError::new(ErrorCode::Internal, err.to_string())
}
