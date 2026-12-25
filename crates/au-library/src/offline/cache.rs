//! Copies a played stream into the playback cache before the player removes it.

use std::sync::Arc;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::VersionId;
use au_contracts::platform::Files;
use au_contracts::rt::BoxFut;
use tokio::sync::mpsc::UnboundedSender;

use super::worker::Event;

const CHUNK: u32 = 256 * 1024;

/// Reads `source` in chunks, writes `temp`, then renames it to `target`.
pub(crate) fn copy(
    files: Arc<dyn Files>,
    source: String,
    temp: String,
    target: String,
    version: VersionId,
    generation: u64,
    events: UnboundedSender<Event>,
) -> BoxFut<'static, ()> {
    Box::pin(async move {
        match run(files.as_ref(), &source, &temp, &target).await {
            Ok(bytes) => {
                let _ = events.send(Event::CacheDone {
                    version,
                    generation,
                    path: target,
                    bytes,
                });
            }
            Err(error) => {
                remove_if_there(files.as_ref(), &temp).await;
                let _ = events.send(Event::CacheFailed {
                    version,
                    generation,
                    code: error.code,
                });
            }
        }
    })
}

async fn run(files: &dyn Files, source: &str, temp: &str, target: &str) -> Result<u64, CoreError> {
    let mut offset = 0u64;
    let mut first = true;
    loop {
        let chunk = files.read_at(source, offset, CHUNK).await?;
        if chunk.is_empty() {
            break;
        }
        let len = chunk.len() as u64;
        if first {
            files.write(temp, chunk).await?;
            first = false;
        } else {
            let new_len = files.append(temp, chunk).await?;
            if new_len != offset.saturating_add(len) {
                return Err(CoreError::new(
                    ErrorCode::Corrupt,
                    "the cached file has an unexpected length",
                ));
            }
        }
        offset = offset.saturating_add(len);
    }
    if first {
        files.write(temp, Vec::new()).await?;
    }
    files.rename(temp, target).await?;
    Ok(offset)
}

async fn remove_if_there(files: &dyn Files, path: &str) {
    let _ = files.remove(path).await;
}
