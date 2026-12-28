//! Bytes of a song, from a file or a stream, ready before they are needed.

mod cache;
mod fetch;
mod http;
mod storage;
mod streams;

use std::ops::Range;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync};
use tokio::sync::watch;

use crate::decode::ByteSource;

pub use cache::{CacheSlot, CacheWindow, SongCache};
pub use fetch::Hungry;
pub use streams::Streams;

/// Turns the place of a song into its bytes.
pub trait ByteOpener: MaybeSend + MaybeSync {
    /// A stream answers as soon as it can say anything: the rest arrives while it plays.
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>>;

    /// Only playback loads have a token. Probes and sound effects never enter the song cache.
    fn open_song(&self, item: &au_contracts::audio::PlayItem) -> BoxFut<'static, Result<Opened, CoreError>> {
        self.open(item.source.clone())
    }
}

pub struct Opened {
    pub bytes: Box<dyn ByteSource>,
    /// How much of a stream has arrived. `None` for a file, where everything is there.
    pub arrived: Option<watch::Receiver<Arrived>>,
}

/// How much of a stream is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Arrived {
    /// In bytes, in order, apart from each other.
    pub parts: Vec<Range<u64>>,
    /// Of the whole, when the server says it.
    pub len: Option<u64>,
    /// Explicit duration of a finite HTTP resource, independent of byte coverage.
    pub duration_ms: Option<u32>,
    /// The file with the untouched stream, once every byte is there.
    pub stored: Option<String>,
    /// Hold decoding until all the bytes arrive on a slow link.
    pub finishing: bool,
}

/// Opens files and nothing else.
#[derive(Clone, Copy, Debug, Default)]
pub struct Files;

impl ByteOpener for Files {
    fn open(&self, source: StreamSource) -> BoxFut<'static, Result<Opened, CoreError>> {
        Box::pin(async move {
            #[cfg(not(target_family = "wasm"))]
            if let StreamSource::File { path } = &source {
                let bytes = Box::new(file::FileBytes::open(path)?);
                return Ok(Opened { bytes, arrived: None });
            }
            drop(source);
            Err(CoreError::new(ErrorCode::Unsupported, "only files can be opened here"))
        })
    }
}

#[cfg(not(target_family = "wasm"))]
mod file {
    use std::fs::File;
    use std::io::{self, ErrorKind, Read, Seek, SeekFrom};

    use au_contracts::error::{CoreError, ErrorCode};

    use crate::decode::ByteSource;

    pub(super) struct FileBytes {
        file: File,
        len: u64,
    }

    impl FileBytes {
        pub(super) fn open(path: &str) -> Result<Self, CoreError> {
            let file = File::open(path).and_then(|file| Ok((file.metadata()?.len(), file)));
            match file {
                Ok((len, file)) => Ok(Self { file, len }),
                Err(error) => {
                    let code = match error.kind() {
                        ErrorKind::NotFound => ErrorCode::NotFound,
                        ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
                        _ => ErrorCode::MediaUnplayable,
                    };
                    // Without the path: it can stand in a log.
                    Err(CoreError::new(
                        code,
                        format!("the file cannot be opened: {}", error.kind()),
                    ))
                }
            }
        }
    }

    impl Read for FileBytes {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.file.read(buffer)
        }
    }

    impl Seek for FileBytes {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.file.seek(to)
        }
    }

    impl ByteSource for FileBytes {
        fn len(&self) -> Option<u64> {
            Some(self.len)
        }

        fn is_live(&self) -> bool {
            false
        }
    }
}
