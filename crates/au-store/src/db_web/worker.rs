//! Serialize both kinds of jobs on a single message port. A microtask alone would starve worker messages
//! while a scan submits the next transaction as soon as the previous one completes.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use js_sys::Promise;
use rusqlite::Connection;
use wasm_bindgen::prelude::*;

use super::Pool;
use crate::db::executor::{Executor, ReadJob, WriteJob};

// web-sys gates Web Locks behind web_sys_unstable_apis. Keep the pending request cancellable:
// dropping an open future must release even a lock whose callback hasn't run yet.
#[wasm_bindgen(inline_js = r#"
let released = Promise.resolve();
export function request() {
    let release;
    const held = new Promise(resolve => { release = resolve; });
    let finish;
    const granted = new Promise((resolve, reject) => {
        finish = released.then(() => navigator.locks.request("aurestia-db", {ifAvailable: true}, lock => {
            resolve(!!lock);
            if (lock) return held;
        })).catch(reject);
    });
    return { granted, release() { release(); released = finish; } };
}

const channel = new MessageChannel();
const jobs = [];
channel.port1.onmessage = () => jobs.shift()();
export function enqueue(job) {
    jobs.push(job);
    channel.port2.postMessage(null);
}
"#)]
extern "C" {
    type Request;
    fn request() -> Request;
    #[wasm_bindgen(method, getter, structural)]
    fn granted(this: &Request) -> Promise;
    #[wasm_bindgen(method, structural)]
    fn release(this: &Request);
    fn enqueue(job: JsValue);
}

pub(super) struct Lock(Request);

impl Lock {
    pub(super) async fn acquire() -> Result<Self, CoreError> {
        let lock = Self(request());
        let granted = lock.0.granted().await.map_err(|_| {
            CoreError::new(
                ErrorCode::Unsupported,
                "browser database requires Web Locks in a secure worker",
            )
        })?;
        if granted.as_bool() != Some(true) {
            return Err(CoreError::new(
                ErrorCode::Conflict,
                "another tab already has the database open",
            ));
        }
        Ok(lock)
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        self.0.release();
    }
}

// The shared Executor interface is Send + Sync. Keep the worker's non-Send OPFS handles here.
// The origin lock guarantees a single owner. Each submitted job keeps it alive until delivery.
thread_local! {
    static OPEN: RefCell<Option<Rc<Database>>> = const { RefCell::new(None) };
}

struct Database {
    // Drop in this order, also when the last Db was dropped with work still outstanding.
    conn: RefCell<Connection>,
    _pool: Pool,
    _lock: Lock,
}

struct Worker;

pub(super) fn executor(conn: Connection, pool: Pool, lock: Lock) -> Arc<dyn Executor> {
    OPEN.set(Some(Rc::new(Database {
        conn: RefCell::new(conn),
        _pool: pool,
        _lock: lock,
    })));
    Arc::new(Worker)
}

impl Drop for Worker {
    fn drop(&mut self) {
        drop(OPEN.take());
    }
}

fn submit(job: impl FnOnce(&mut Connection) + 'static) -> Result<(), CoreError> {
    let db = OPEN
        .with_borrow(Clone::clone)
        .ok_or_else(|| CoreError::new(ErrorCode::Internal, "the database has stopped"))?;
    let run = Closure::once_into_js(AssertUnwindSafe(move || {
        // On unwinding targets the dropped reply tells the caller Internal, just as on native.
        let _ = catch_unwind(AssertUnwindSafe(|| job(&mut db.conn.borrow_mut())));
    }));
    enqueue(run);
    Ok(())
}

impl Executor for Worker {
    fn read(&self, job: ReadJob) -> Result<(), CoreError> {
        submit(move |conn| {
            if conn.execute_batch("PRAGMA query_only=ON").is_ok() {
                job(conn);
            }
        })
    }

    fn write(&self, job: WriteJob) -> Result<(), CoreError> {
        submit(move |conn| {
            if conn.execute_batch("PRAGMA query_only=OFF").is_ok() {
                job(conn);
            }
        })
    }
}
