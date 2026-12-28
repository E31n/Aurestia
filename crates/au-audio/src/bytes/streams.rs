//! The decoder only reads published extents. The latest read wins over older seek requests.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::SourceId;
use au_contracts::model::Codec;
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::Net;
use tokio::sync::watch;

use super::fetch::{Download, Hungry, Want};
use super::http::Remote;
use super::storage::{Reader, Writer};
use super::{Arrived, ByteOpener, Files, Opened};
use crate::decode::ByteSource;

/// HTTP and local files. The spill directory is unused in the browser.
pub struct Streams {
    net: Arc<Net>,
    spill: PathBuf,
    rt: Arc<dyn Runtime>,
    source: SourceId,
    duration_ms: u32,
    whole: Option<Arc<Hungry>>,
    #[cfg(not(target_family = "wasm"))]
    memory: Option<(Arc<super::SongCache>, au_contracts::audio::PlayToken)>,
}

impl Streams {
    pub fn new(net: Arc<Net>, spill: PathBuf, rt: Arc<dyn Runtime>) -> Self {
        // StreamSource carries no database id. Never borrow a real provider's certificate exceptions.
        Self {
            net,
            spill,
            rt,
            source: SourceId(0),
            duration_ms: 0,
            whole: None,
            #[cfg(not(target_family = "wasm"))]
            memory: None,
        }
    }

    /// Load all of a song, not only the next half minute. Then a lost connection does not stop it, and it can be
    /// kept. All streams share `hungry`: what one of them needs soon comes before what another one needs later.
    pub fn whole(mut self, hungry: Arc<Hungry>) -> Self {
        self.whole = Some(hungry);
        self
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn in_memory(mut self, cache: Arc<super::SongCache>, token: au_contracts::audio::PlayToken) -> Self {
        self.memory = Some((cache, token));
        self
    }

    /// Library duration helps compare download speed to the actual file size.
    pub fn duration(mut self, ms: u32) -> Self {
        self.duration_ms = ms;
        self
    }

    /// Use a provider's own certificate rules when its id is known to the caller.
    pub fn with_source(mut self, source: SourceId) -> Self {
        self.source = source;
        self
    }
}

impl ByteOpener for Streams {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        let StreamSource::Http {
            url,
            headers,
            supports_range,
            content_length,
            expires_at,
            format,
        } = source
        else {
            return Files.open(source);
        };
        let remote = Remote::new(
            self.net.clone(),
            url,
            headers,
            supports_range,
            content_length,
            expires_at,
            self.source,
        );
        let rt = self.rt.clone();
        let spill = self.spill.clone();
        let duration_ms = self.duration_ms;
        #[cfg(not(target_family = "wasm"))]
        let memory = self.memory.clone();
        let whole = match &self.whole {
            _ if cfg!(target_family = "wasm") => None,
            // Its decoder can only jump when everything is here, and such files are small.
            None if format.codec == Codec::Mp3 => Some(Arc::default()),
            whole => whole.clone(),
        };
        Box::pin(async move {
            let remote = remote?;
            #[cfg(not(target_family = "wasm"))]
            let (reader, writer) = match memory {
                Some((cache, token)) => Writer::memory(cache, token),
                None => Writer::create(&spill)?,
            };
            #[cfg(target_family = "wasm")]
            let (reader, writer) = Writer::create(&spill)?;
            let (progress, mut arrived) = watch::channel(Arrived::default());
            let (want, wanted) = watch::channel(Want { at: 0, missing: true });
            let failed = Arc::new(OnceLock::new());
            let download = Download::new(remote, writer, format, rt.clone(), wanted, progress, failed.clone())
                .duration(duration_ms)
                .whole(whole);
            let task = start(&*rt, Box::pin(download.run()));
            // Symphonia's probe interprets an empty initial read as an unknown format.
            // Wait asynchronously for the first publication, never inside Read.
            let first = arrived.changed().await;
            if let Some(error) = failed.get() {
                return Err(error.clone());
            }
            first.map_err(|_| CoreError::new(ErrorCode::Cancelled, "audio stream opening was cancelled"))?;
            let bytes = StreamBytes {
                _task: task,
                reader,
                at: 0,
                mp3: format.codec == Codec::Mp3,
                want,
                arrived: arrived.clone(),
                failed,
            };
            Ok(Opened {
                bytes: Box::new(bytes),
                arrived: Some(arrived),
            })
        })
    }
}

#[cfg(not(target_family = "wasm"))]
type Cancel = au_contracts::rt::TaskHandle;

#[cfg(not(target_family = "wasm"))]
fn start(rt: &dyn Runtime, task: BoxFut<'static, ()>) -> Cancel {
    rt.spawn("au-audio-stream", task)
}

// ByteSource must be Send even in the browser. The runtime's task handle there is local.
#[cfg(target_family = "wasm")]
type Cancel = tokio::sync::oneshot::Sender<()>;

#[cfg(target_family = "wasm")]
fn start(rt: &dyn Runtime, task: BoxFut<'static, ()>) -> Cancel {
    let (cancel, stop) = tokio::sync::oneshot::channel();
    rt.spawn(
        "au-audio-stream",
        Box::pin(async move {
            tokio::select! {
                biased;
                _ = stop => {}
                () = task => {}
            }
        }),
    )
    .detach();
    cancel
}

struct StreamBytes {
    _task: Cancel,
    reader: Reader,
    at: u64,
    mp3: bool,
    want: watch::Sender<Want>,
    arrived: watch::Receiver<Arrived>,
    failed: Arc<OnceLock<CoreError>>,
}

impl ByteSource for StreamBytes {
    fn len(&self) -> Option<u64> {
        // Symphonia probes for APE and ID3v1 at the last 160 bytes of any seekable
        // source with a length. Do not force a sequential download just for these tags.
        // Absolute seeks and Arrived::len remain available from the start.
        let progress = self.arrived.borrow();
        progress
            .len
            .filter(|&len| progress.available_to(len.saturating_sub(160)) == len)
    }

    fn is_live(&self) -> bool {
        // The exact MP3 frame index walks the whole file at open time.
        self.mp3 && !self.arrived.borrow().complete()
    }
}

impl Seek for StreamBytes {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
            SeekFrom::End(by) => self
                .arrived
                .borrow()
                .len
                .ok_or(io::ErrorKind::Unsupported)?
                .checked_add_signed(by),
        };
        // Decoder probes rewind after WouldBlock. Only a read expresses actual demand.
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

impl Read for StreamBytes {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() {
            return Ok(0);
        }
        if let Some(error) = self.failed.get() {
            return Err(io::Error::other(error.clone()));
        }
        let available = {
            let progress = self.arrived.borrow();
            if progress.len.is_some_and(|len| self.at >= len) {
                return Ok(0);
            }
            progress.available_to(self.at) - self.at
        };
        if available == 0 {
            self.want.send_replace(Want {
                at: self.at,
                missing: true,
            });
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let n = available.min(out.len() as u64) as usize;
        let read = self.reader.read(self.at, &mut out[..n])?;
        self.at += read as u64;
        self.want.send_replace(Want {
            at: self.at,
            missing: false,
        });
        Ok(read)
    }
}
