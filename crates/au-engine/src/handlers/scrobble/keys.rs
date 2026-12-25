//! Where the Last.fm application key comes from.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_scrobble::LastFmApp;

use crate::spine::EngineCx;

/// The Last.fm application credentials. The built-in pair comes from the build; tests replace it.
pub struct LastFmKeys(Mutex<Option<LastFmApp>>);

impl Default for LastFmKeys {
    fn default() -> Self {
        Self(Mutex::new(LastFmApp::built_in()))
    }
}

impl LastFmKeys {
    pub fn set(&self, app: Option<LastFmApp>) {
        *lock(&self.0) = app;
    }

    pub(super) fn get(&self) -> Option<LastFmApp> {
        lock(&self.0).clone()
    }
}

pub(super) fn of(cx: &EngineCx) -> Arc<LastFmKeys> {
    cx.state()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
