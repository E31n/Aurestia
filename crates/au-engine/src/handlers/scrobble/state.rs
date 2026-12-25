//! What the scrobbling module keeps between calls.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::LoginService;
use au_contracts::rt::TaskHandle;
use au_scrobble::Account;
use tokio::sync::watch;

use crate::spine::EngineCx;

/// Sessions, refused logins, the pending Last.fm browser login and a nudge for the sender tasks.
pub(super) struct State {
    accounts: Mutex<BTreeMap<LoginService, Account>>,
    paused: Mutex<BTreeSet<LoginService>>,
    wake: watch::Sender<u64>,
    poll: Mutex<Option<TaskHandle>>,
    generation: AtomicU64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            accounts: Mutex::default(),
            paused: Mutex::default(),
            wake: watch::channel(0).0,
            poll: Mutex::default(),
            generation: AtomicU64::new(0),
        }
    }
}

pub(super) fn of(cx: &EngineCx) -> Arc<State> {
    cx.state()
}

impl State {
    pub(super) fn account(&self, service: LoginService) -> Option<Account> {
        lock(&self.accounts).get(&service).cloned()
    }

    pub(super) fn set_account(&self, service: LoginService, account: Option<Account>) {
        let mut accounts = lock(&self.accounts);
        match account {
            Some(account) => {
                accounts.insert(service, account);
            }
            None => {
                accounts.remove(&service);
            }
        }
    }

    pub(super) fn is_paused(&self, service: LoginService) -> bool {
        lock(&self.paused).contains(&service)
    }

    pub(super) fn pause(&self, service: LoginService) {
        lock(&self.paused).insert(service);
    }

    pub(super) fn resume(&self, service: LoginService) {
        lock(&self.paused).remove(&service);
    }

    /// Wakes every sender task.
    pub(super) fn wake(&self) {
        self.wake
            .send_modify(|generation| *generation = generation.wrapping_add(1));
    }

    pub(super) fn watch(&self) -> watch::Receiver<u64> {
        self.wake.subscribe()
    }

    pub(super) fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    pub(super) fn set_poll(&self, handle: Option<TaskHandle>) {
        let old = std::mem::replace(&mut *lock(&self.poll), handle);
        drop(old);
    }

    /// Stops the browser login that waits for Last.fm. Its late answers are ignored.
    pub(super) fn cancel_poll(&self) {
        self.next_generation();
        self.set_poll(None);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
