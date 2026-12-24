//! A byte source whose read positions can be handed out independently.

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, Mutex};

use symphonia::core::io::MediaSource;

use super::ByteSource;

struct Shared {
    source: Box<dyn ByteSource>,
    cursor: u64,
}

/// One independent read position over a shared [`ByteSource`].
#[derive(Clone)]
pub(super) struct SourceHandle {
    shared: Arc<Mutex<Shared>>,
    pos: u64,
    len: Option<u64>,
    live: bool,
}

impl SourceHandle {
    pub(super) fn new(source: Box<dyn ByteSource>) -> Self {
        let len = source.len();
        let live = source.is_live();
        Self {
            shared: Arc::new(Mutex::new(Shared { source, cursor: 0 })),
            pos: 0,
            len,
            live,
        }
    }

    pub(super) fn at_start(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
            pos: 0,
            len: self.len,
            live: self.live,
        }
    }

    pub(super) fn is_live(&self) -> bool {
        self.live
    }

    pub(super) fn byte_len_cached(&self) -> Option<u64> {
        self.len
    }
}

impl Read for SourceHandle {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut shared = self
            .shared
            .lock()
            .map_err(|_| io::Error::other("audio source lock is poisoned"))?;
        if shared.cursor != self.pos {
            shared.source.seek(SeekFrom::Start(self.pos))?;
            shared.cursor = self.pos;
        }
        let read = shared.source.read(buf)?;
        let next = self
            .pos
            .checked_add(read as u64)
            .ok_or_else(|| io::Error::other("audio source position overflowed"))?;
        self.pos = next;
        shared.cursor = next;
        Ok(read)
    }
}

impl Seek for SourceHandle {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        let pos = match from {
            SeekFrom::Start(offset) => offset,
            SeekFrom::Current(delta) => self
                .pos
                .checked_add_signed(delta)
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "audio seek is out of range"))?,
            SeekFrom::End(delta) => {
                let len = self
                    .len
                    .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "audio length is unknown"))?;
                len.checked_add_signed(delta)
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "audio seek is out of range"))?
            }
        };
        self.pos = pos;
        Ok(pos)
    }
}

impl MediaSource for SourceHandle {
    fn is_seekable(&self) -> bool {
        !self.live
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}
