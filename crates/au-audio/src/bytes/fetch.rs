//! One runtime task owns the HTTP body, its cursor and all writes to the backing store.

use std::sync::{Arc, OnceLock};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::{AudioFormat, Codec};
use au_contracts::rt::Runtime;
use au_net::http::retry_delay_ms;
use tokio::sync::watch;

use super::Arrived;
use super::http::{Connection, Remote, changed};
use super::storage::Writer;

const INDEX: u64 = 64 * 1024;
const IDLE: u64 = 60_000;

#[derive(Clone, Copy)]
pub(super) struct Want {
    pub at: u64,
    pub missing: bool,
}

pub(super) struct Download {
    remote: Remote,
    writer: Writer,
    parts: Arrived,
    ahead: u64,
    tail: bool,
    rt: Arc<dyn Runtime>,
    wanted: watch::Receiver<Want>,
    progress: watch::Sender<Arrived>,
    failed: Arc<OnceLock<CoreError>>,
}

fn read_ahead(format: AudioFormat) -> u64 {
    let pcm = u64::from(format.sample_rate_hz.unwrap_or(48_000))
        * u64::from(format.channels.unwrap_or(2))
        * u64::from(format.bit_depth.unwrap_or(16));
    let bits = match format.bitrate_kbps.filter(|n| *n > 0) {
        Some(kbps) => u64::from(kbps) * 1_000,
        None if format.is_lossless() => pcm,
        None => 256_000,
    };
    let bytes = (bits * 30 / 8).max(INDEX);
    // Leave room for the decoder's history and for index probes.
    if cfg!(target_family = "wasm") { bytes.min(8 * 1024 * 1024) } else { bytes }
}

impl Download {
    pub fn new(
        remote: Remote,
        writer: Writer,
        format: AudioFormat,
        rt: Arc<dyn Runtime>,
        wanted: watch::Receiver<Want>,
        progress: watch::Sender<Arrived>,
        failed: Arc<OnceLock<CoreError>>,
    ) -> Self {
        Self {
            remote,
            writer,
            parts: Arrived::default(),
            ahead: read_ahead(format),
            tail: matches!(format.codec, Codec::Aac | Codec::HeAac | Codec::Alac | Codec::Opus | Codec::Vorbis),
            rt,
            wanted,
            progress,
            failed,
        }
    }

    pub async fn run(mut self) {
        if let Err(error) = self.fetch().await {
            let _ = self.failed.set(error);
            // A blocked decoder only tries again when its progress receiver wakes up.
            self.progress.send_modify(|_| {});
        }
    }

    async fn fetch(&mut self) -> Result<(), CoreError> {
        let mut connection = None;
        let mut published = false;
        let mut deadline = self.rt.mono_ms().saturating_add(IDLE);
        let mut retries = 0;
        loop {
            let want = *self.wanted.borrow_and_update();
            let gap = self.parts.available_to(want.at);
            let missing = want.missing && gap == want.at;
            let active = connection.as_ref().map(|c: &Connection| c.at);
            let idle = self.rt.mono_ms() >= deadline && !missing;
            // A local rewind does not start a new request. Retain the outstanding body until
            // the reader needs another extent or the inactivity deadline passes.
            let elsewhere = self.remote.ranges && active.is_some_and(|at| at != gap) && !missing;
            let buffered = gap - want.at >= self.ahead || self.parts.len.is_some_and(|len| gap >= len);
            if idle {
                connection = None;
            }
            let offset = if self.remote.ranges { gap } else { 0 };
            if missing && active.is_some_and(|at| at != gap && (self.remote.ranges || at > gap)) {
                connection = None;
            }

            // Reads are the only activity signal ByteOpener receives. An outstanding miss
            // must keep making progress even when no new read comes in during a stall.
            let until_idle = deadline.saturating_sub(self.rt.mono_ms());
            let pulled = tokio::select! {
                biased;
                result = self.wanted.changed() => {
                    if result.is_err() {
                        return Ok(());
                    }
                    deadline = self.rt.mono_ms().saturating_add(IDLE);
                    continue;
                }
                () = self.rt.sleep_ms(until_idle), if !idle && !missing => continue,
                result = pull(&mut self.remote, &mut connection, offset, &*self.rt),
                    if !idle && !elsewhere && !buffered => result,
            };
            let (at, chunk) = match pulled {
                Ok(result) => result,
                Err(error) if error.retryable && retries < 3 && !self.remote.expired(&*self.rt) => {
                    connection = None;
                    let after = match error.code {
                        ErrorCode::RateLimited { retry_after_ms } => retry_after_ms,
                        _ => None,
                    };
                    tokio::select! {
                        _ = self.wanted.changed() => deadline = self.rt.mono_ms().saturating_add(IDLE),
                        () = self.rt.sleep_ms(retry_delay_ms(retries, after)) => {}
                    }
                    retries += 1;
                    continue;
                }
                Err(error) => return Err(error),
            };
            self.parts.len = self.remote.len;
            if let Some(bytes) = chunk {
                if self.parts.len.is_some_and(|len| at + bytes.len() as u64 > len) {
                    return Err(changed());
                }
                if self.parts.available_to(at) < at + bytes.len() as u64 {
                    self.writer.write(at, &bytes, want.at, &mut self.parts)?;
                    retries = 0;
                }
            } else {
                connection = None;
                if !self.remote.ranges || self.remote.len.is_none() {
                    self.remote.set_len(at)?;
                    self.parts.len = Some(at);
                }
            }
            if !published {
                let head = self.parts.available_to(0);
                if head < 32 * 1024 && !self.parts.complete() {
                    continue;
                }
                if self.tail && self.remote.ranges && let Some(len) = self.parts.len {
                    let start = len.saturating_sub(INDEX);
                    if start > head {
                        self.index(start, len).await?;
                    } else if head < len {
                        continue;
                    }
                }
                published = true;
            }
            let complete = self.parts.complete();
            if complete {
                self.writer.finish(&mut self.parts);
            }
            self.progress.send_replace(self.parts.clone());
            if complete {
                return Ok(());
            }
        }
    }

    async fn index(&mut self, mut at: u64, end: u64) -> Result<(), CoreError> {
        let mut connection = None;
        while at < end {
            let (start, chunk) = pull(&mut self.remote, &mut connection, at, &*self.rt).await?;
            if let Some(bytes) = chunk {
                self.writer.write(start, &bytes, 0, &mut self.parts)?;
                at = start + bytes.len() as u64;
            } else {
                connection = None;
            }
        }
        Ok(())
    }
}

async fn pull(
    remote: &mut Remote,
    connection: &mut Option<Connection>,
    offset: u64,
    rt: &dyn Runtime,
) -> Result<(u64, Option<Vec<u8>>), CoreError> {
    let body = match connection {
        Some(body) => body,
        None => connection.insert(remote.connect(offset, rt).await?),
    };
    let at = body.at;
    Ok((at, body.next().await?))
}
