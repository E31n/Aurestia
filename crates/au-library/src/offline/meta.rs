//! What a partial `.part` file was a part of: its validator, length, quality and resolved format.

use au_contracts::engine::Quality;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::AudioFormat;
use au_contracts::platform::Files;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct JobMeta {
    pub(crate) quality: Quality,
    #[serde(default)]
    pub(crate) etag: Option<String>,
    #[serde(default)]
    pub(crate) modified: Option<String>,
    #[serde(default)]
    pub(crate) total: Option<u64>,
    #[serde(default)]
    pub(crate) format: Option<AudioFormat>,
}

impl JobMeta {
    /// The value `If-Range` takes: a strong ETag, else `Last-Modified`.
    pub(crate) fn validator(&self) -> Option<&str> {
        self.etag
            .as_deref()
            .filter(|tag| !tag.starts_with("W/"))
            .or(self.modified.as_deref())
    }
}

pub(crate) async fn load(files: &dyn Files, path: &str) -> Option<JobMeta> {
    let bytes = files.read(path).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub(crate) async fn save(files: &dyn Files, path: &str, meta: &JobMeta) -> Result<(), CoreError> {
    let bytes = serde_json::to_vec(meta)
        .map_err(|_| CoreError::new(ErrorCode::Internal, "the download notes could not be written"))?;
    files.write(path, bytes).await
}
