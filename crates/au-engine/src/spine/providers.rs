//! The sources that can be asked.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use au_contracts::ids::SourceId;
use au_contracts::provider::{MediaProvider, Providers};

use super::lock;

/// Every source that is switched on. One that is switched off or removed is not in here, so nothing new is loaded from
/// it. `handlers::sources` fills it.
#[derive(Default)]
pub struct ProviderSet(Mutex<BTreeMap<SourceId, Arc<dyn MediaProvider>>>);

impl ProviderSet {
    /// Takes the place of an older one for the same source.
    pub fn put(&self, provider: Arc<dyn MediaProvider>) {
        let old = lock(&self.0).insert(provider.source(), provider);
        drop(old); // outside the lock: closing a source is its own business
    }

    pub fn remove(&self, source: SourceId) {
        let old = lock(&self.0).remove(&source);
        drop(old);
    }
}

impl Providers for ProviderSet {
    fn get(&self, id: SourceId) -> Option<Arc<dyn MediaProvider>> {
        lock(&self.0).get(&id).cloned()
    }

    fn enabled(&self) -> Vec<Arc<dyn MediaProvider>> {
        lock(&self.0).values().cloned().collect()
    }
}
