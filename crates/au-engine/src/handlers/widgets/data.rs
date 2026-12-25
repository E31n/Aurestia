//! Reads used during rendering are snapshots. List futures stay in the host, and statistics
//! are refreshed after the library publishes a committed revision and at local midnight.

use std::sync::{Arc, OnceLock};

use au_contracts::engine::{Query, QueryResult, Slices, StatsRange, StatsReport};
use au_contracts::error::CoreError;
use au_contracts::home::{ArtRef, ArtState};
use au_contracts::ids::UnixMs;
use au_contracts::rt::BoxFut;
use au_widgets::catalog::AppData;
use tokio::sync::watch;

use crate::spine::EngineCx;

pub(super) struct Data {
    cx: EngineCx,
    slices: Slices,
    stats: watch::Sender<StatsReport>,
}

impl Data {
    pub fn shared(cx: &EngineCx) -> Arc<Self> {
        cx.state::<OnceLock<Arc<Self>>>()
            .get_or_init(|| {
                Arc::new(Self {
                    cx: cx.clone(),
                    slices: cx.slices.watch(),
                    stats: watch::Sender::default(),
                })
            })
            .clone()
    }

    pub fn local_ms(&self) -> i64 {
        let now = self.unix_ms();
        now.saturating_add(i64::from(self.utc_offset_min(now)) * 60_000)
    }

    // The UTC offset at tomorrow's midnight can differ from the one in force now.
    pub fn until_midnight(&self) -> i64 {
        let now = self.unix_ms();
        let offset = i64::from(self.utc_offset_min(now)) * 60_000;
        let remaining = 86_400_000 - now.saturating_add(offset).rem_euclid(86_400_000);
        let next = i64::from(self.utc_offset_min(now.saturating_add(remaining))) * 60_000;
        let adjusted = remaining + offset - next;
        if adjusted > 0 { adjusted } else { remaining }
    }

    pub fn refresh(&self) -> BoxFut<'static, bool> {
        let stats = self.stats.clone();
        let query = self.query(Query::Stats { range: StatsRange::All });
        Box::pin(async move {
            if let Ok(QueryResult::Stats(report)) = query.await {
                return stats.send_if_modified(|old| {
                    if *old == report {
                        return false;
                    }
                    *old = report;
                    true
                });
            }
            false
        })
    }
}

impl AppData for Data {
    fn slices(&self) -> &Slices {
        &self.slices
    }

    fn query(&self, q: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        self.cx.query(q)
    }

    fn art(&self, art: &ArtRef) -> ArtState {
        self.cx.widget_art(art)
    }

    fn unix_ms(&self) -> UnixMs {
        self.cx.rt.unix_ms()
    }

    fn mono_ms(&self) -> u64 {
        self.cx.rt.mono_ms()
    }

    fn utc_offset_min(&self, at: UnixMs) -> i32 {
        self.cx.platform.utc_offset_min(at)
    }

    fn stats(&self) -> StatsReport {
        self.stats.borrow().clone()
    }
}
