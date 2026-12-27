//! Local comparison and application. The network is never awaited while
//! holding the edit lock shared with the playlist handler.

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::{Playlist, SyncState};
use au_contracts::provider::{PlaylistWrite, RemotePlaylist};
use au_store::playlists::{NewPlaylist, PlaylistRepo, PlaylistSyncInfo};

use super::items::{Index, Item, keys, local_only, server};
use super::{Choice, PlaylistSync, SyncReport, merge};

#[derive(PartialEq)]
pub(super) struct Local {
    pub id: PlaylistId,
    pub name: String,
    pub tracks: Vec<TrackId>,
    pub info: PlaylistSyncInfo,
    pub state: SyncState,
}

impl Local {
    pub async fn load(repo: &PlaylistRepo, id: PlaylistId) -> Result<Self, CoreError> {
        let list = repo
            .list()
            .await?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| CoreError::new(ErrorCode::NotFound, "playlist no longer exists"))?;
        Self::read(repo, list).await
    }

    pub async fn read(repo: &PlaylistRepo, list: Playlist) -> Result<Self, CoreError> {
        let info = repo.sync_info(list.id).await?;
        let tracks = repo.all_items(list.id).await?.into_iter().map(|p| p.track).collect();
        Ok(Self {
            id: list.id,
            name: list.name,
            state: list.sync,
            info,
            tracks,
        })
    }

    pub fn source(&self) -> Result<SourceId, CoreError> {
        self.info
            .source
            .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "playlist has no server"))
    }

    pub fn base(&self) -> Result<Option<RemotePlaylist>, CoreError> {
        self.info
            .base_json
            .as_deref()
            .map(|json| {
                serde_json::from_str(json).map_err(|_| CoreError::new(ErrorCode::Corrupt, "invalid playlist base"))
            })
            .transpose()
    }

    fn compare(
        &self,
        index: &Index,
        remote: Option<&RemotePlaylist>,
        choice: Option<Choice>,
    ) -> Result<Action, CoreError> {
        let base = self.base()?;
        let original = base.as_ref().map_or(&[][..], |p| p.items.as_slice());
        let mine = index.project(&self.tracks, original);
        let own = || Action::Keep {
            name: self.name.clone(),
            items: mine.clone(),
        };
        if choice == Some(Choice::KeepMine) {
            return Ok(own());
        }
        if choice == Some(Choice::TakeTheirs) {
            return Ok(match remote {
                Some(row) => Action::Keep {
                    name: row.name.clone(),
                    items: server(&row.items),
                },
                None => Action::Remove,
            });
        }
        if self.state == SyncState::Conflict {
            return Ok(Action::Conflict);
        }
        let Some(row) = remote else {
            if self.info.remote_key.is_none() {
                return Ok(own());
            }
            // This also protects a local-only addition, even after a successful
            // push of the other songs marked the server portion as synced.
            return Ok(
                if base.is_some_and(|b| self.name == b.name && mine == server(&b.items)) {
                    Action::Remove
                } else {
                    Action::Conflict
                },
            );
        };

        let old_name = base.as_ref().map_or(self.name.as_str(), |b| &b.name);
        let name = if self.name == old_name {
            row.name.clone()
        } else if row.name == old_name || row.name == self.name {
            self.name.clone()
        } else {
            return Ok(Action::Conflict);
        };
        let merged = merge(&server(original), &mine, &server(&row.items));
        Ok(if merged.conflicts.is_empty() {
            Action::Keep {
                name,
                items: merged.items,
            }
        } else {
            Action::Conflict
        })
    }
}

enum Action {
    Keep { name: String, items: Vec<Item> },
    Conflict,
    Remove,
}

fn change(name: &str, items: Vec<String>, remote: Option<&RemotePlaylist>) -> Option<PlaylistWrite> {
    let Some(row) = remote else {
        return Some(PlaylistWrite::Create {
            name: name.to_owned(),
            items,
        });
    };
    if items != row.items {
        Some(PlaylistWrite::Replace {
            key: row.key.clone(),
            items,
            base: row.revision.clone(),
        })
    } else if name != row.name {
        Some(PlaylistWrite::Rename {
            key: row.key.clone(),
            name: name.to_owned(),
            base: row.revision.clone(),
        })
    } else {
        None
    }
}

impl PlaylistSync {
    pub(super) async fn remember(
        &self,
        id: PlaylistId,
        source: SourceId,
        row: Option<&RemotePlaylist>,
    ) -> Result<(), CoreError> {
        let base_json = row
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| CoreError::new(ErrorCode::Internal, "could not encode playlist base"))?;
        let info = PlaylistSyncInfo {
            source: Some(source),
            remote_key: row.map(|p| p.key.clone()),
            remote_rev: row.and_then(|p| p.revision.clone()),
            base_json,
        };
        self.repo.set_sync_info(id, info, self.rt.unix_ms()).await
    }

    pub(super) async fn import(&self, source: SourceId, index: &Index, row: &RemotePlaylist) -> Result<(), CoreError> {
        let tracks = index.tracks(&server(&row.items))?;
        let mut new = NewPlaylist::manual(&row.name);
        new.source = Some(source);
        new.sync = SyncState::Pending;
        let now = self.rt.unix_ms();
        let id = self.repo.create(new, now).await?;
        self.repo.replace_items(id, &tracks, now).await?;
        self.remember(id, source, Some(row)).await?;
        self.repo.set_sync(id, SyncState::Synced, now).await
    }

    pub(super) async fn conflict(&self, id: PlaylistId, report: &mut SyncReport) -> Result<(), CoreError> {
        self.repo.set_sync(id, SyncState::Conflict, self.rt.unix_ms()).await?;
        report.conflicts.insert(id);
        Ok(())
    }

    pub(super) async fn mixed_servers(&self, local: &Local) -> Result<bool, CoreError> {
        if !self.repo.needs_other_server(local.id, local.source()?).await? {
            return Ok(false);
        }
        if local.state != SyncState::LocalOnly {
            self.repo
                .set_sync(local.id, SyncState::LocalOnly, self.rt.unix_ms())
                .await?;
        }
        Ok(true)
    }

    /// Inside the edit lock, compare the actual items again before any destructive
    /// write. Timestamps alone cannot distinguish two edits in the same tick.
    pub(super) async fn apply(
        &self,
        local: &Local,
        index: &Index,
        row: Option<&RemotePlaylist>,
        choice: Option<Choice>,
        report: &mut SyncReport,
    ) -> Result<Option<PlaylistWrite>, CoreError> {
        let id = local.id;
        // Also covers pulls and queued writes from before the cross-server edit.
        if self.mixed_servers(local).await? {
            return Ok(None);
        }
        if let Some(remote) = row {
            index.check_keys(&remote.items)?;
        }
        let action = local.compare(index, row, choice)?;
        let now = self.rt.unix_ms();
        match action {
            Action::Conflict => self.conflict(id, report).await?,
            Action::Remove => {
                self.check(local).await?;
                self.repo.delete(id).await?;
            }
            Action::Keep { name, items } => {
                let tracks = index.tracks(&items)?;
                let op = change(&name, keys(&items), row);
                report.local_only.insert(id, local_only(&items));
                if op.is_some() && row.is_some_and(|p| !p.writable) {
                    self.conflict(id, report).await?;
                    return Ok(None);
                }
                if local.tracks != tracks || local.name != name {
                    self.check(local).await?;
                    if local.tracks != tracks {
                        self.repo.replace_items(id, &tracks, now).await?;
                    }
                    if local.name != name {
                        self.repo.rename(id, &name, now).await?;
                    }
                }
                if local.base()?.as_ref() != row || (row.is_none() && local.info.remote_key.is_some()) {
                    self.remember(id, local.source()?, row).await?;
                }
                let state = if op.is_some() {
                    SyncState::Pending
                } else {
                    SyncState::Synced
                };
                if local.state != state {
                    self.repo.set_sync(id, state, now).await?;
                }
                return Ok(op);
            }
        }
        Ok(None)
    }

    async fn check(&self, local: &Local) -> Result<(), CoreError> {
        if &Local::load(&self.repo, local.id).await? != local {
            return Err(CoreError::new(ErrorCode::Conflict, "playlist changed during sync"));
        }
        Ok(())
    }
}
