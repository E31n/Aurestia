//! Change pages can be larger than a sink batch. Keep only one page and pending removals.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::provider::{Capabilities, ScanBatch, ScanSink, SyncCursor};
use au_net::http::Method;
use serde::Deserialize;

use crate::HttpPluginProvider;
use crate::catalog::Track;
use crate::limits::{valid_cursor, valid_id};

const BATCH: usize = 500;
const MAX_PAGES: usize = 4096;
const MAX_REMOVALS: usize = 100_000;
const MAX_REMOVAL_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct Changes {
    upserts: Vec<Track>,
    removed: Vec<String>,
    cursor: String,
    more: bool,
}

impl HttpPluginProvider {
    fn check_scan(&self, sink: &dyn ScanSink) -> Result<(), CoreError> {
        if sink.cancelled() {
            return Err(self.client.error(ErrorCode::Cancelled, "plugin scan cancelled"));
        }
        Ok(())
    }

    pub(crate) async fn changes(
        &self,
        since: Option<SyncCursor>,
        sink: &mut dyn ScanSink,
    ) -> Result<SyncCursor, CoreError> {
        let mut cursor = since.unwrap_or_else(|| SyncCursor(String::new()));
        if !self.caps.contains(Capabilities::INDEXABLE) {
            return Ok(cursor);
        }
        if !valid_cursor(&cursor.0) {
            return Err(self.client.error(ErrorCode::InvalidInput, "invalid plugin scan cursor"));
        }
        let mut seen = BTreeSet::new();
        let mut removed = BTreeSet::new();
        let mut removal_bytes = 0;
        let mut done = 0_u32;
        loop {
            self.check_scan(sink)?;
            if seen.len() >= MAX_PAGES || !seen.insert(cursor.0.clone()) {
                return Err(self.client.corrupt());
            }
            let mut req = self.client.request(Method::Get, &["changes"])?;
            req.url.query_pairs_mut().append_pair("cursor", &cursor.0);
            let page: Changes = self.client.json(req).await?;
            self.check_scan(sink)?;
            if !valid_cursor(&page.cursor) || (page.more && (page.cursor.is_empty() || seen.contains(&page.cursor))) {
                return Err(self.client.corrupt());
            }
            cursor = SyncCursor(page.cursor);
            for id in page.removed {
                if !valid_id(&id) {
                    return Err(self.client.corrupt());
                }
                let bytes = id.len();
                if removed.insert(id) {
                    removal_bytes += bytes;
                    if removed.len() > MAX_REMOVALS || removal_bytes > MAX_REMOVAL_BYTES {
                        return Err(self.client.corrupt());
                    }
                }
            }
            // A later page can restore items. Reconcile before announcing the final total.
            for track in &page.upserts {
                if removed.remove(&track.id) {
                    removal_bytes -= track.id.len();
                }
            }
            let count = page.upserts.len();
            let total = (!page.more).then_some(done + count as u32 + removed.len() as u32);
            let mut tracks = page.upserts.into_iter();
            for _ in (0..count).step_by(BATCH) {
                self.check_scan(sink)?;
                let upserts = tracks
                    .by_ref()
                    .take(BATCH)
                    .map(|track| track.into_remote(&self.client))
                    .collect::<Result<Vec<_>, _>>()?;
                done += upserts.len() as u32;
                sink.batch(ScanBatch {
                    upserts,
                    removed: Vec::new(),
                    done,
                    total,
                })
                .await?;
            }
            self.check_scan(sink)?;
            if !page.more {
                break;
            }
        }

        // The sink stages removals until done == total. No network or decoding can fail after this point.
        let total = done + removed.len() as u32;
        let mut pending = removed.into_iter();
        while done < total {
            self.check_scan(sink)?;
            let removed: Vec<_> = pending.by_ref().take(BATCH).collect();
            done += removed.len() as u32;
            sink.batch(ScanBatch {
                upserts: Vec::new(),
                removed,
                done,
                total: Some(total),
            })
            .await?;
        }
        Ok(cursor)
    }
}
