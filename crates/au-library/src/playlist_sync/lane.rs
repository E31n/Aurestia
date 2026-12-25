//! The lane contains playlist ids. Only the sending worker advances the base,
//! and an acknowledgement retires exactly the entry that it answered.

use std::collections::BTreeSet;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, UnixMs};
use au_contracts::model::SyncState;
use au_contracts::provider::{Capabilities, PlaylistWrite};
use au_contracts::rt::BoxFut;
use au_store::outbox::{FailOutcome, retry_at};

use super::items::Index;
use super::local::Local;
use super::{PlaylistSync, SyncReport, fetch};

const LANE: &str = "playlists";
// Room for replace and rename, even after losing a race. A continually
// changing server must yield to the other entries and normal backoff.
const MAX_ATTEMPTS: usize = 6;

impl PlaylistSync {
    pub(super) async fn enqueue(&self, id: PlaylistId, source: SourceId) -> Result<(), CoreError> {
        self.outbox
            .push(LANE, Some(&id.0.to_string()), Some(source), &id, self.rt.unix_ms())
            .await?;
        Ok(())
    }

    pub(super) async fn queued(&self) -> Result<BTreeSet<PlaylistId>, CoreError> {
        self.outbox
            .due(LANE, UnixMs::MAX, u32::MAX)
            .await?
            .iter()
            .map(|e| e.payload())
            .collect()
    }

    pub fn flush(&self) -> BoxFut<'_, Result<SyncReport, CoreError>> {
        Box::pin(async move {
            let _network = self.network.lock().await;
            let mut report = SyncReport::default();
            self.drain(&mut report).await?;
            Ok(report)
        })
    }

    pub(super) async fn drain(&self, report: &mut SyncReport) -> Result<(), CoreError> {
        let due = self.outbox.due(LANE, self.rt.unix_ms(), u32::MAX).await?;
        for entry in due {
            let id = entry.payload::<PlaylistId>()?;
            let Some(source) = entry.source else {
                return Err(CoreError::new(ErrorCode::Corrupt, "playlist entry has no source"));
            };
            match self.send(id, source, report).await {
                Ok(()) => self.outbox.succeed(entry.id).await?,
                Err(error) => {
                    let permanent = matches!(
                        error.code,
                        ErrorCode::PermissionDenied
                            | ErrorCode::Unsupported
                            | ErrorCode::InvalidInput
                            | ErrorCode::NotFound
                    );
                    report.failed.push((id, error));
                    if permanent {
                        self.outbox.succeed(entry.id).await?;
                        self.stop_waiting(id, report).await?;
                        continue;
                    }
                    let retry = retry_at(self.rt.unix_ms(), entry.attempts.saturating_add(1));
                    if let FailOutcome::Dropped(notice) = self.outbox.fail(entry.id, retry).await? {
                        report.dropped.push(notice);
                        self.stop_waiting(id, report).await?;
                    }
                }
            }
        }
        Ok(())
    }

    async fn stop_waiting(&self, id: PlaylistId, report: &mut SyncReport) -> Result<(), CoreError> {
        let _edit = self.edit().await;
        if !self.queued().await?.contains(&id)
            && self
                .repo
                .list()
                .await?
                .iter()
                .any(|p| p.id == id && p.sync == SyncState::Pending)
        {
            self.conflict(id, report).await?;
        }
        Ok(())
    }

    async fn send(&self, id: PlaylistId, source: SourceId, report: &mut SyncReport) -> Result<(), CoreError> {
        let provider = self.provider(source)?;
        for _ in 0..MAX_ATTEMPTS {
            let info = match self.repo.sync_info(id).await {
                Ok(info) if info.source == Some(source) => info,
                Ok(_) => return Ok(()),
                Err(error) if error.code == ErrorCode::NotFound => return Ok(()),
                Err(error) => return Err(error),
            };
            let row = fetch(provider.as_ref(), info.remote_key.as_deref()).await?;
            let op = {
                let _edit = self.edit().await;
                let local = Local::load(&self.repo, id).await?;
                if local.info != info {
                    continue;
                }
                let mut index = Index::local(&self.library, source, &local.tracks).await?;
                if let Some(remote) = &row {
                    index.include(&self.library, source, &remote.items).await?;
                }
                let Some(op) = self.apply(&local, &index, row.as_ref(), None, report).await? else {
                    return Ok(());
                };
                op
            };
            if !provider.capabilities().contains(Capabilities::PLAYLISTS_WRITE) {
                return Err(CoreError::new(ErrorCode::Unsupported, "source cannot write playlists"));
            }
            // A revisionless source has no conditional write. Narrow the race
            // by comparing the entire ordered list again immediately before it.
            if let Some(snapshot) = &row
                && snapshot.revision.is_none()
                && fetch(provider.as_ref(), Some(&snapshot.key)).await?.as_ref() != Some(snapshot)
            {
                continue;
            }
            let answer = match provider.write_playlist(&op).await {
                Err(error) if error.code == ErrorCode::Conflict => continue,
                Err(error) if error.code == ErrorCode::NotFound && row.is_some() => {
                    if fetch(provider.as_ref(), info.remote_key.as_deref()).await?.is_none() {
                        continue;
                    }
                    return Err(error);
                }
                result => result?,
            };

            // Save what the server accepted, never copy a late answer over the
            // current local list. A second edit or an outstanding rename then
            // becomes the next change against this exact base.
            let _edit = self.edit().await;
            let latest = Local::load(&self.repo, id).await?;
            if latest.info.source != Some(source) || latest.info.remote_key != info.remote_key {
                return Err(CoreError::new(
                    ErrorCode::Conflict,
                    "playlist link changed during write",
                ));
            }
            if !matches!(op, PlaylistWrite::Create { .. }) && Some(&answer.key) != info.remote_key.as_ref() {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    "provider answered for another playlist",
                ));
            }
            self.remember(id, source, Some(&answer)).await?;
            let confirmed = Local::load(&self.repo, id).await?;
            let mut index = Index::local(&self.library, source, &confirmed.tracks).await?;
            index.include(&self.library, source, &answer.items).await?;
            if self
                .apply(&confirmed, &index, Some(&answer), None, report)
                .await?
                .is_none()
            {
                return Ok(());
            }
        }
        Err(CoreError::new(
            ErrorCode::Conflict,
            "playlist kept changing during sync",
        ))
    }
}
