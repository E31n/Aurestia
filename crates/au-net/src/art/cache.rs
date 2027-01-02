//! Files are immutable. Publish a replacement in the repository only after its write succeeds.

use std::fmt::Write as _;

use au_contracts::error::ErrorCode;
use au_contracts::home::{ArtPreview, ArtProblem, ArtState};
use au_contracts::ids::UnixMs;
use au_store::media::ArtCacheEntry;
use sha2::{Digest, Sha256};

use super::media::{self, Media};
use super::{ArtLoader, Kind};
use crate::http::Response;

pub(super) struct Stored {
    pub entry: ArtCacheEntry,
    moving: bool,
    alpha: bool,
}

impl Stored {
    pub fn ready(&self) -> ArtState {
        ArtState::Ready {
            path: self.entry.path.clone(),
            width: self.entry.width,
            height: self.entry.height,
            moving: self.moving,
            page: self.entry.page_url.clone(),
        }
    }

    pub fn preview(self) -> ArtPreview {
        let row = self.entry;
        ArtPreview {
            image_url: row.image_url.unwrap_or_else(|| row.url.clone()),
            link: row.url,
            page: row.page_url,
            path: row.path,
            width: row.width,
            height: row.height,
            bytes: row.bytes,
            has_alpha: self.alpha,
        }
    }

    pub fn stale(&self, now: UnixMs) -> bool {
        now.saturating_sub(self.entry.fetched_at) >= 30 * 86_400_000
    }
}

// Bind bytes to the link as well. Evicting one link must not delete an identical picture kept for another.
fn fingerprint(key: &str, bytes: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(key.as_bytes());
    hash.update([0]);
    hash.update(bytes);
    let mut name = String::with_capacity(64);
    for byte in hash.finalize() {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

impl ArtLoader {
    pub(super) async fn picked(&self, path: &str, kind: Kind) -> Result<Stored, ArtProblem> {
        // `Files` ends at the app's own folders. The platform reads what somebody picked elsewhere.
        let bytes = match (
            self.files.read_at(path, 0, kind.limit() as u32 + 1).await,
            &self.platform,
        ) {
            (Ok(bytes), _) => bytes,
            (Err(_), Some(platform)) => {
                platform
                    .read_chosen(path, kind.limit())
                    .await
                    .map_err(|error| match error.code {
                        ErrorCode::InvalidInput => ArtProblem::TooLarge,
                        _ => ArtProblem::NotFound,
                    })?
            }
            (Err(_), None) => return Err(ArtProblem::NotFound),
        };
        let media = kind.validate(bytes)?;
        // Imports are permanent user files, separate from expendable downloads.
        let copy = self.describe("", &media, None, None);
        // The name holds the hash and writes are whole, so an existing copy is the same file.
        if copy.entry.path != path && self.files.read_at(&copy.entry.path, 0, 1).await.is_err() {
            self.files
                .write(&copy.entry.path, media.bytes)
                .await
                .map_err(|_| ArtProblem::Blocked)?;
        }
        Ok(copy)
    }

    pub(super) async fn cached(&self, url: &str, kind: Kind) -> Option<Stored> {
        let mut entry = self.repo.art(url).await.ok()??;
        if (entry.width == 0) != matches!(kind, Kind::Sound) || entry.bytes > kind.limit() {
            return None;
        }
        let bytes = self.files.read_at(&entry.path, 0, entry.bytes as u32 + 1).await.ok()?;
        let name = entry.path.rsplit('/').next()?;
        if bytes.len() as u64 != entry.bytes || !name.starts_with(&fingerprint(url, &bytes)) {
            return None;
        }
        let moving = name.contains(".moving.");
        let alpha = name.contains(".alpha.");
        entry.last_used_at = self.rt.unix_ms();
        let _ = self.repo.art_touch(url, entry.last_used_at).await;
        if let Kind::Picture(side) = kind
            && !moving
            && entry.width.max(entry.height) > side
            && let Ok(media) = media::picture(bytes, side)
        {
            let mut smaller = self.describe(url, &media, entry.image_url.clone(), entry.page_url.clone());
            smaller.entry.etag.clone_from(&entry.etag);
            smaller.entry.fetched_at = entry.fetched_at;
            if self.publish(&smaller, media.bytes, Some(&entry)).await.is_ok() {
                return Some(smaller);
            }
        }
        Some(Stored { entry, moving, alpha })
    }

    fn describe(&self, url: &str, media: &Media, image_url: Option<String>, page_url: Option<String>) -> Stored {
        let hash = fingerprint(url, &media.bytes);
        let folder = if url.is_empty() { "picked" } else { "cache" };
        let motion = if media.moving { ".moving" } else { "" };
        let alpha = if media.alpha { ".alpha" } else { "" };
        let path = format!("{}/{folder}/{hash}{motion}{alpha}.{}", self.dir, media.extension);
        let now = self.rt.unix_ms();
        Stored {
            entry: ArtCacheEntry {
                url: url.to_owned(),
                image_url,
                page_url,
                path,
                etag: None,
                width: media.width,
                height: media.height,
                bytes: media.bytes.len() as u64,
                fetched_at: now,
                last_used_at: now,
            },
            moving: media.moving,
            alpha: media.alpha,
        }
    }

    pub(super) async fn store(
        &self,
        url: &str,
        kind: Kind,
        response: Response,
        page: Option<String>,
        previous: Option<&ArtCacheEntry>,
    ) -> Result<Stored, ArtProblem> {
        if response.status == 304 {
            let old = previous.filter(|row| row.etag.is_some()).ok_or(ArtProblem::NotFound)?;
            let _guard = self.writer.lock().await;
            let mut row = self
                .repo
                .art(url)
                .await
                .map_err(|_| ArtProblem::Blocked)?
                .filter(|row| row.path == old.path)
                .ok_or(ArtProblem::NotFound)?;
            row.fetched_at = self.rt.unix_ms();
            row.last_used_at = row.fetched_at;
            self.repo.save_art(row.clone()).await.map_err(|_| ArtProblem::Blocked)?;
            let name = row.path.rsplit('/').next().unwrap_or_default();
            return Ok(Stored {
                moving: name.contains(".moving."),
                alpha: name.contains(".alpha."),
                entry: row,
            });
        }
        let media = kind.validate(response.body)?;
        let mut copy = self.describe(url, &media, Some(response.url.into()), page);
        copy.entry.etag = response.headers.get("etag").map(str::to_owned);
        self.publish(&copy, media.bytes, previous).await?;
        Ok(copy)
    }

    async fn publish(&self, copy: &Stored, bytes: Vec<u8>, previous: Option<&ArtCacheEntry>) -> Result<(), ArtProblem> {
        let _guard = self.writer.lock().await;
        let row = &copy.entry;
        let old = self.repo.art(&row.url).await.map_err(|_| ArtProblem::Blocked)?;
        if let Some(previous) = previous
            && old.as_ref().is_none_or(|old| old.path != previous.path)
        {
            return Err(ArtProblem::NotFound);
        }
        self.files
            .write(&row.path, bytes)
            .await
            .map_err(|_| ArtProblem::Blocked)?;
        let replaced = old.as_ref().is_some_and(|old| old.path == row.path);
        if self.repo.save_art(row.clone()).await.is_err() {
            if !replaced {
                let _ = self.files.remove(&row.path).await;
            }
            return Err(ArtProblem::Blocked);
        }
        if let Some(old) = old
            && !replaced
        {
            self.discard(&old.path).await;
        }
        let mut pinned = self
            .pins
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        pinned.insert(row.url.clone());
        if let Ok(evicted) = self.repo.art_evict_except(self.config.cache_bytes, pinned).await {
            for entry in evicted {
                self.discard(&entry.path).await;
            }
        }
        Ok(())
    }

    async fn discard(&self, path: &str) {
        if let Some(name) = path.strip_prefix(&format!("{}/cache/", self.dir))
            && name.len() > 64
            && !name.contains(['/', '\\'])
        {
            let _ = self.files.remove(path).await;
        }
    }
}
