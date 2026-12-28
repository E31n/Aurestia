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

/// How many streams have less than their half minute.
#[derive(Default)]
pub struct Hungry(watch::Sender<usize>);

pub(super) struct Download {
    remote: Remote,
    writer: Writer,
    parts: Arrived,
    ahead: u64,
    duration_ms: u32,
    kbps: Option<u32>,
    tail: u64,
    initial: u64,
    rt: Arc<dyn Runtime>,
    wanted: watch::Receiver<Want>,
    progress: watch::Sender<Arrived>,
    failed: Arc<OnceLock<CoreError>>,
    whole: Option<(Arc<Hungry>, watch::Receiver<usize>)>,
    hungry: bool,
}

impl Drop for Download {
    fn drop(&mut self) {
        self.set_hungry(false);
    }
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
    if cfg!(target_family = "wasm") {
        bytes.min(8 * 1024 * 1024)
    } else {
        bytes
    }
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
            duration_ms: 0,
            kbps: format.bitrate_kbps,
            tail: match format.codec {
                Codec::Aac | Codec::HeAac | Codec::Alac | Codec::Opus | Codec::Vorbis => INDEX,
                // FLAC seeks relative to EOF and so requires a known length at probe time.
                Codec::Flac => 160,
                _ => 0,
            },
            // A live MP3 cannot recover by seeking. Prime the pipeline's two seconds plus
            // its packet lookahead before handing the live decoder its first bytes.
            initial: if format.codec == Codec::Mp3 {
                (read_ahead(format) / 10 + 16 * 1024).max(32 * 1024)
            } else {
                32 * 1024
            },
            rt,
            wanted,
            progress,
            failed,
            whole: None,
            hungry: false,
        }
    }

    pub fn duration(mut self, ms: u32) -> Self {
        self.duration_ms = ms;
        self
    }

    pub fn whole(mut self, others: Option<Arc<Hungry>>) -> Self {
        self.whole = others.map(|hungry| {
            let changes = hungry.0.subscribe();
            (hungry, changes)
        });
        self
    }

    fn set_hungry(&mut self, now: bool) {
        if let Some((all, _)) = &self.whole
            && self.hungry != now
        {
            self.hungry = now;
            all.0.send_modify(|count| {
                if now {
                    *count += 1
                } else {
                    *count = count.saturating_sub(1)
                }
            });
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
        let mut speed = Speed::default();
        'fetch: loop {
            let want = {
                let current = self.wanted.borrow_and_update();
                if current.has_changed() {
                    deadline = self.rt.mono_ms().saturating_add(IDLE);
                }
                *current
            };
            let reached = self.parts.available_to(want.at);
            let missing = want.missing && reached == want.at;
            let idle = !self.parts.finishing && published && self.rt.mono_ms() >= deadline && !missing;
            let to_the_end = self.parts.len.is_some_and(|len| reached >= len);
            let enough = published && (to_the_end || reached - want.at >= self.ahead);
            self.set_hungry(!enough && !idle);
            // The rest of the song can wait until every stream has its half minute.
            let calm = match &mut self.whole {
                // Recheck after the response headers arrive. A rolling RAM buffer
                // would otherwise keep refetching evicted ranges of oversized files.
                Some((_, count)) => *count.borrow_and_update() == 0 && self.writer.can_buffer_whole(self.remote.len),
                None => false,
            };
            let mut gap = reached;
            if (self.parts.finishing || (enough && to_the_end && calm)) && self.remote.ranges {
                // After a jump forward: what was left out.
                gap = self.parts.available_to(0);
                if connection.as_ref().is_some_and(|c: &Connection| c.at != gap) {
                    connection = None;
                }
            }
            let active = connection.as_ref().map(|c: &Connection| c.at);
            // A local rewind does not start a new request. Retain the outstanding body until
            // the reader needs another extent or the inactivity deadline passes.
            let elsewhere = self.remote.ranges && active.is_some_and(|at| at != gap) && !missing;
            let buffered = !self.parts.finishing && enough && (!calm || self.parts.len.is_some_and(|len| gap >= len));
            if idle {
                connection = None;
            }
            let offset = if self.remote.ranges { gap } else { 0 };
            if missing && active.is_some_and(|at| at != gap && (self.remote.ranges || at > gap)) {
                connection = None;
            }

            // Reads are the only activity signal ByteOpener receives. An outstanding miss
            // must keep making progress even when no new read comes in during a stall.
            let pulling = self.parts.finishing || (!idle && !elsewhere && !buffered);
            let started = self.rt.mono_ms();
            let others = &mut self.whole;
            let pulled = {
                let mut next = std::pin::pin!(pull(&mut self.remote, &mut connection, offset, &*self.rt));
                loop {
                    let until_idle = deadline.saturating_sub(self.rt.mono_ms());
                    tokio::select! {
                        biased;
                        result = self.wanted.changed() => {
                            if result.is_err() {
                                return Ok(());
                            }
                            deadline = self.rt.mono_ms().saturating_add(IDLE);
                            let new = *self.wanted.borrow_and_update();
                            // During a reconnect, reads from the same extent must not keep
                            // cancelling the request before its headers can arrive.
                            if !pulling || self.parts.available_to(new.at) != reached || new.missing != missing {
                                continue 'fetch;
                            }
                        }
                        () = async {
                            match others {
                                Some((_, count)) if enough => {
                                    let _ = count.changed().await;
                                }
                                _ => std::future::pending().await,
                            }
                        } => continue 'fetch,
                        () = self.rt.sleep_ms(until_idle), if published && !idle && !missing && !self.parts.finishing => continue 'fetch,
                        result = &mut next, if pulling => break result,
                    }
                }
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
            self.parts.duration_ms = self.remote.duration_ms;
            if let Some(bytes) = chunk {
                if !self.parts.finishing
                    && let Some(len) = self.parts.len.filter(|&n| n > 0)
                    && self.writer.can_buffer_whole(Some(len))
                {
                    let duration = self.parts.duration_ms.unwrap_or(self.duration_ms);
                    let required = if duration > 0 {
                        (len as f64 * 8.0) / f64::from(duration)
                    } else {
                        f64::from(self.kbps.unwrap_or_default())
                    };
                    self.parts.finishing = speed.slow(self.rt.mono_ms().saturating_sub(started), bytes.len(), required);
                }
                if self.parts.len.is_some_and(|len| at + bytes.len() as u64 > len) {
                    return Err(changed());
                }
                // A server without ranges starts at zero again after a pause. Never
                // overwrite published bytes while the reader may be using them.
                let mut cursor = at;
                let end = at + bytes.len() as u64;
                while cursor < end {
                    cursor = self.parts.available_to(cursor);
                    if cursor >= end {
                        break;
                    }
                    let stop = self
                        .parts
                        .parts
                        .iter()
                        .find(|p| p.start > cursor)
                        .map_or(end, |p| p.start.min(end));
                    let new = &bytes[(cursor - at) as usize..(stop - at) as usize];
                    self.writer.write(cursor, new, want.at, &mut self.parts)?;
                    retries = 0;
                    cursor = stop;
                }
            } else {
                connection = None;
                if !self.remote.ranges {
                    self.remote.set_len(at)?;
                    self.parts.len = Some(at);
                } else if self.remote.len.is_none() {
                    // EOF of a 206 with an unknown total only ends that response.
                    // Continue sequentially, reusing the published prefix above,
                    // until a full response confirms the length or reaches EOF.
                    self.remote.ranges = false;
                }
            }
            if !published {
                let head = self.parts.available_to(0);
                if head < self.initial && !self.parts.complete() {
                    continue;
                }
                if self.tail > 0
                    && self.remote.ranges
                    && let Some(len) = self.parts.len
                {
                    let start = len.saturating_sub(self.tail);
                    if start > head {
                        self.index(start, len).await?;
                    } else if head < len {
                        continue;
                    }
                }
                published = true;
                deadline = self.rt.mono_ms().saturating_add(IDLE);
            }
            let complete = self.parts.complete();
            if complete {
                self.parts.finishing = false;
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

/// Count time spent receiving bytes, not pauses for read-ahead or a single
/// network outage. Four seconds below 90% of the recording rate is sustained.
#[derive(Default)]
struct Speed {
    ms: u64,
    bytes: u64,
    long_chunk: bool,
}

impl Speed {
    fn slow(&mut self, elapsed: u64, bytes: usize, required_kbps: f64) -> bool {
        if elapsed > 2_000 && !self.long_chunk {
            *self = Self {
                long_chunk: true,
                ..Self::default()
            };
            return false;
        }
        self.long_chunk = elapsed > 2_000;
        self.ms += elapsed;
        self.bytes += bytes as u64;
        if self.ms < 4_000 {
            return false;
        }
        let slow = (self.bytes as f64 * 8.0) < required_kbps * 0.9 * self.ms as f64;
        *self = Self::default();
        slow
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
    // Net's timeout covers the response head only. A silent body must eventually
    // release its host permit so a retry can resume at the first missing byte.
    tokio::select! {
        biased;
        chunk = body.next() => Ok((at, chunk?)),
        () = rt.sleep_ms(20_000) => Err(CoreError::new(ErrorCode::Timeout, "the audio stream stalled")),
    }
}
