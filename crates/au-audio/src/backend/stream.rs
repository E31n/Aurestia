//! Opening and progress notifications belong to the lifetime of a single play token.

use std::future::pending;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::audio::{AudioEvent, PlayItem, PlayToken, Span};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::AudioFormat;
use au_contracts::rt::BoxFut;
use tokio::sync::watch;

use super::output::Output;
use crate::bytes::{Arrived, ByteOpener, Opened};
use crate::decode::{ByteSource, Decoder, is_not_yet, not_yet};
use crate::pipeline::{Reopen, Source};

pub(super) struct Song {
    pub item: PlayItem,
    pub start_ms: u32,
    pub seq: u32,
    pub source: Option<Source>,
    opening: Option<BoxFut<'static, Result<Opened, CoreError>>>,
    arrived: Option<watch::Receiver<Arrived>>,
    header: Option<SharedBytes>,
    progress: Option<Arrived>,
    buffered_at: Option<u64>,
    hint_sent: bool,
    stored: bool,
    downloading: bool,
    prepared: bool,
}

impl Song {
    pub fn new(item: PlayItem, start_ms: u32, open: &dyn ByteOpener) -> Self {
        let opening = Some(open.open_song(&item));
        Self {
            item,
            start_ms,
            seq: 0,
            source: None,
            opening,
            arrived: None,
            header: None,
            progress: None,
            buffered_at: None,
            hint_sent: false,
            stored: false,
            downloading: false,
            prepared: false,
        }
    }

    /// It was opened to come next, and shall be heard now, from `start_ms` on.
    pub fn taken_up(mut self, item: PlayItem, start_ms: u32) -> Self {
        let (format, duration_ms) = (self.item.format, self.item.duration_ms);
        self.item = item;
        if self.source.is_some() {
            self.item.format = format;
            if duration_ms > 0 {
                self.item.duration_ms = duration_ms;
            }
        }
        self.start_ms = start_ms;
        self.prepared = false;
        self.buffered_at = None;
        self.downloading = false;
        self.hint_sent = false;
        self.progress = self.arrived.as_ref().map(|rx| rx.borrow().clone()).or(self.progress);
        self
    }

    pub async fn change(slot: &mut Option<Self>) -> (PlayToken, Result<(), CoreError>) {
        let Some(song) = slot else { return pending().await };
        let token = song.item.token;
        (token, song.update().await)
    }

    async fn update(&mut self) -> Result<(), CoreError> {
        if let Some(opening) = &mut self.opening {
            let Opened { bytes, arrived } = opening.await?;
            self.opening = None;
            self.arrived = arrived;
            if self.arrived.is_none() {
                return self.decode(bytes, None);
            }
            self.header = Some(SharedBytes(Arc::new(Mutex::new(bytes))));
        } else if let Some(rx) = &mut self.arrived {
            if rx.changed().await.is_err() {
                self.arrived = None;
                if self.source.as_ref().is_none_or(|source| source.blocked) {
                    return Err(incomplete());
                }
                return Ok(());
            }
        } else {
            return pending().await;
        }
        self.progress = self.arrived.as_mut().map(|rx| rx.borrow_and_update().clone());
        if self.progress.as_ref().is_some_and(|progress| progress.finishing) {
            return Ok(());
        }
        if let Some(source) = &mut self.source {
            source.arrived();
        } else if let Some(header) = self.header.clone() {
            match self.decode(Box::new(header.clone()), Some(header.clone())) {
                Ok(()) => self.header = None,
                Err(error) if is_not_yet(&error) => {
                    // Decoder::open takes ownership, even when part of the header is still absent.
                    header.lock().rewind().map_err(|_| incomplete())?;
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn decode(&mut self, bytes: Box<dyn ByteSource>, stream: Option<SharedBytes>) -> Result<(), CoreError> {
        let hint = self.item.format;
        let reopen = stream.filter(|bytes| bytes.is_live()).map(|bytes| -> Reopen {
            Box::new(move |beginning| {
                if bytes.is_live() && !beginning {
                    // The browser keeps only a part, so there it would never come.
                    let never = CoreError::new(ErrorCode::Unsupported, "this stream cannot be searched");
                    return Err(if cfg!(target_family = "wasm") { never } else { not_yet() });
                }
                bytes.lock().rewind().map_err(|_| incomplete())?;
                Decoder::open(Box::new(bytes.clone()), hint)
            })
        });
        let source = Source::new(Decoder::open(bytes, hint)?, reopen);
        self.item.format = source.format();
        self.item.duration_ms = source.duration_ms(self.item.duration_ms);
        self.source = Some(source);
        Ok(())
    }

    /// Its format and length, when this is the moment it was opened.
    pub fn prepare_next(&mut self, rate: u32) -> Option<(AudioFormat, u32)> {
        if self.prepared {
            return None;
        }
        self.reset_next(rate);
        self.prepared.then_some((self.item.format, self.item.duration_ms))
    }

    pub fn reset_next(&mut self, rate: u32) {
        if let Some(source) = &mut self.source {
            source.reset(0, rate, self.item.trim, None);
            self.prepared = true;
        }
    }

    pub fn fill(&mut self, output: &Output, seconds: usize) -> Result<(), CoreError> {
        if self.arrived.as_ref().is_some_and(|rx| rx.borrow().finishing) {
            return Ok(());
        }
        let Some(source) = &mut self.source else { return Ok(()) };
        if !source.end && !source.blocked {
            let token = self.item.token;
            let rate = output.info.sample_rate_hz as usize;
            let buffered = output.pipeline().buffered(token);
            let want = (seconds * rate).saturating_sub(buffered);
            if want > 0 {
                // Bounded turns let a new command interrupt a long preload.
                let batch = source.read(want.min((rate / 2).max(1)))?;
                output.pipeline().feed(token, batch);
            }
        }
        self.can_resume()
    }

    fn can_resume(&self) -> Result<(), CoreError> {
        if self.arrived.is_none() && self.source.as_ref().is_some_and(|source| source.blocked) {
            return Err(incomplete());
        }
        Ok(())
    }

    pub fn report(&mut self, now: u64, events: &mut Vec<AudioEvent>) {
        let Some(progress) = &self.progress else { return };
        let token = self.item.token;
        // Keep server estimates out of Loaded and PlayItem. The decoder and
        // the eventual completed-file probe may know a more precise length.
        if self.item.duration_ms == 0
            && self.source.is_some()
            && !self.hint_sent
            && let Some(duration_ms) = progress.duration_ms.filter(|ms| *ms > 0)
        {
            events.push(AudioEvent::DurationHint { token, duration_ms });
            self.hint_sent = true;
        }
        if !self.stored
            && progress.complete()
            && let Some(path) = progress.stored.clone()
        {
            events.push(AudioEvent::Stored { token, path });
            self.stored = true;
        }
        if self.downloading == progress.finishing && self.buffered_at.is_some_and(|at| now.saturating_sub(at) < 1_000) {
            return;
        }
        let Some(len) = progress.len.filter(|&len| len > 0) else {
            return;
        };
        if progress.finishing || self.downloading {
            self.downloading = progress.finishing;
            let percent = progress.finishing.then(|| {
                let bytes: u64 = progress.parts.iter().map(|part| part.end - part.start).sum();
                (u128::from(bytes) * 100 / u128::from(len)).min(99) as u8
            });
            events.push(AudioEvent::DownloadProgress { token, percent });
        }
        let duration = match self.item.duration_ms {
            0 => progress.duration_ms.unwrap_or(0),
            ms => ms,
        };
        let time = |byte: u64| (u128::from(byte.min(len)) * u128::from(duration) / u128::from(len)) as u32;
        let spans = progress
            .parts
            .iter()
            .map(|p| Span {
                start_ms: time(p.start),
                end_ms: time(p.end),
            })
            .filter(|span| span.end_ms > span.start_ms)
            .take(16)
            .collect();
        events.push(AudioEvent::Buffered { token, spans });
        self.buffered_at = Some(now);
        self.progress = None;
    }
}

fn incomplete() -> CoreError {
    CoreError::new(
        ErrorCode::Offline,
        "the stream closed before the requested bytes arrived",
    )
}

// Only used by a streaming decoder. This lock is local to decoder calls on the control task.
#[derive(Clone)]
struct SharedBytes(Arc<Mutex<Box<dyn ByteSource>>>);

impl SharedBytes {
    fn lock(&self) -> MutexGuard<'_, Box<dyn ByteSource>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Read for SharedBytes {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        self.lock().read(out)
    }
}

impl Seek for SharedBytes {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        self.lock().seek(to)
    }
}

impl ByteSource for SharedBytes {
    fn len(&self) -> Option<u64> {
        self.lock().len()
    }

    fn is_live(&self) -> bool {
        self.lock().is_live()
    }
}
