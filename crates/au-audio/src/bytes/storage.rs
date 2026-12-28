//! Publish an extent only after the write. Native reads have their own file position.

use std::ops::Range;

use super::Arrived;

impl Arrived {
    pub(super) fn available_to(&self, at: u64) -> u64 {
        let i = self.parts.partition_point(|p| p.end <= at);
        self.parts.get(i).filter(|p| p.start <= at).map_or(at, |p| p.end)
    }

    pub(crate) fn complete(&self) -> bool {
        self.len.is_some_and(|len| self.available_to(0) == len)
    }

    pub(super) fn insert(&mut self, mut range: Range<u64>) {
        let first = self.parts.partition_point(|p| p.end < range.start);
        let last = self.parts.partition_point(|p| p.start <= range.end);
        if first < last {
            range.start = range.start.min(self.parts[first].start);
            range.end = range.end.max(self.parts[last - 1].end);
        }
        self.parts.splice(first..last, [range]);
    }
}

#[cfg(target_family = "wasm")]
pub(super) use memory::{Reader, Writer};
#[cfg(not(target_family = "wasm"))]
pub(super) use native::{Reader, Writer};

#[cfg(not(target_family = "wasm"))]
mod native {
    use std::io;
    use std::path::Path;
    use std::sync::Arc;

    use au_contracts::audio::PlayToken;
    use au_contracts::error::CoreError;

    use super::{Arrived, disk, memory::Memory};
    use crate::bytes::SongCache;

    pub(in crate::bytes) enum Reader {
        Disk(disk::Reader),
        Ram(Memory),
    }

    pub(in crate::bytes) enum Writer {
        Disk(disk::Writer),
        Ram(Memory, Arc<SongCache>, PlayToken),
    }

    impl Writer {
        pub fn create(spill: &Path) -> Result<(Reader, Self), CoreError> {
            let (reader, writer) = disk::Writer::create(spill)?;
            Ok((Reader::Disk(reader), Self::Disk(writer)))
        }

        pub fn can_buffer_whole(&self, len: Option<u64>) -> bool {
            matches!(self, Self::Disk(_)) || len.is_some_and(|n| n <= super::memory::MAX_BYTES)
        }

        pub fn memory(cache: Arc<SongCache>, token: PlayToken) -> (Reader, Self) {
            let pages = Memory::default();
            (Reader::Ram(pages.clone()), Self::Ram(pages, cache, token))
        }

        pub fn write(&mut self, at: u64, bytes: &[u8], playing: u64, parts: &mut Arrived) -> Result<(), CoreError> {
            match self {
                Self::Disk(file) => file.write(at, bytes, playing, parts),
                Self::Ram(pages, ..) => pages.write(at, bytes, playing, parts),
            }
        }

        pub fn finish(&self, parts: &mut Arrived) {
            match self {
                Self::Disk(file) => file.finish(parts),
                Self::Ram(pages, cache, token) => cache.finish(*token, pages.clone(), parts.len.unwrap_or_default()),
            }
        }
    }

    impl Reader {
        pub fn read(&mut self, at: u64, out: &mut [u8]) -> io::Result<usize> {
            match self {
                Self::Disk(file) => file.read(at, out),
                Self::Ram(pages) => pages.read(at, out),
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
mod disk {
    use std::fs::{self, File, OpenOptions};
    use std::io::{self, Read, Seek, SeekFrom, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use au_contracts::error::{CoreError, ErrorCode};

    use super::Arrived;

    struct Temporary(PathBuf);

    impl Drop for Temporary {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.0);
        }
    }

    pub(in crate::bytes) struct Reader {
        file: File,
        _cleanup: Temporary,
    }

    pub(in crate::bytes) struct Writer {
        file: File,
        path: String,
    }

    fn storage_error(e: io::Error) -> CoreError {
        let code = match e.kind() {
            io::ErrorKind::StorageFull => ErrorCode::StorageFull,
            io::ErrorKind::PermissionDenied => ErrorCode::PermissionDenied,
            _ => ErrorCode::MediaUnplayable,
        };
        CoreError::new(code, format!("audio buffer I/O failed: {}", e.kind()))
    }

    #[cfg(windows)]
    fn sparse(file: &File) {
        use std::os::windows::io::AsRawHandle;

        use windows::Win32::Foundation::HANDLE;
        use windows::Win32::System::IO::DeviceIoControl;
        use windows::Win32::System::Ioctl::FSCTL_SET_SPARSE;

        // Windows otherwise zero-fills the entire gap on the first far seek. Filesystems
        // without sparse support can still store the same bytes as a regular file.
        let mut returned = 0;
        // SAFETY: the synchronous handle stays open throughout the call, there are no data
        // buffers and the writable byte count lives until DeviceIoControl returns.
        let _ = unsafe {
            DeviceIoControl(
                HANDLE(file.as_raw_handle()),
                FSCTL_SET_SPARSE,
                None,
                0,
                None,
                0,
                Some(&mut returned),
                None,
            )
        };
    }

    impl Writer {
        pub fn create(spill: &Path) -> Result<(Reader, Self), CoreError> {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            fs::create_dir_all(spill).map_err(storage_error)?;
            loop {
                let id = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = spill.join(format!("stream-{}-{id}.part", std::process::id()));
                let mut options = OpenOptions::new();
                options.create_new(true).write(true);
                #[cfg(unix)]
                {
                    use std::os::unix::fs::OpenOptionsExt;
                    options.mode(0o600);
                }
                let file = match options.open(&path) {
                    Ok(file) => file,
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(e) => return Err(storage_error(e)),
                };
                let cleanup = Temporary(path);
                #[cfg(windows)]
                sparse(&file);
                let reader = File::open(&cleanup.0).map_err(storage_error)?;
                let path = cleanup
                    .0
                    .to_str()
                    .ok_or_else(|| CoreError::new(ErrorCode::InvalidInput, "the audio buffer path is not Unicode"))?
                    .to_owned();
                return Ok((
                    Reader {
                        file: reader,
                        _cleanup: cleanup,
                    },
                    Self { file, path },
                ));
            }
        }

        pub fn write(&mut self, at: u64, bytes: &[u8], _: u64, parts: &mut Arrived) -> Result<(), CoreError> {
            self.file.seek(SeekFrom::Start(at)).map_err(storage_error)?;
            self.file.write_all(bytes).map_err(storage_error)?;
            parts.insert(at..at + bytes.len() as u64);
            Ok(())
        }

        pub fn finish(&self, parts: &mut Arrived) {
            parts.stored = Some(self.path.clone());
        }
    }

    impl Reader {
        pub fn read(&mut self, at: u64, out: &mut [u8]) -> io::Result<usize> {
            self.file
                .seek(SeekFrom::Start(at))
                .and_then(|_| self.file.read_exact(out))
                .map_err(|e| io::Error::other(storage_error(e)))?;
            Ok(out.len())
        }
    }
}

pub(super) mod memory {
    use std::collections::VecDeque;
    use std::io;
    #[cfg(target_family = "wasm")]
    use std::path::Path;
    use std::sync::{Arc, Mutex, PoisonError};

    use au_contracts::error::{CoreError, ErrorCode};

    use super::Arrived;

    const PAGE: u64 = 64 * 1024;
    #[cfg(target_family = "wasm")]
    const LIMIT: usize = 256; // 16 MiB per stream.
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::bytes) const MAX_BYTES: u64 = 128 << 20;
    #[cfg(not(target_family = "wasm"))]
    const LIMIT: usize = (MAX_BYTES / PAGE) as usize;

    struct Page {
        start: u64,
        bytes: Box<[u8]>,
    }

    #[derive(Clone, Default)]
    pub(in crate::bytes) struct Memory(Arc<Mutex<VecDeque<Page>>>);

    #[cfg(target_family = "wasm")]
    pub(in crate::bytes) type Reader = Memory;
    #[cfg(target_family = "wasm")]
    pub(in crate::bytes) type Writer = Memory;

    impl Memory {
        #[cfg(target_family = "wasm")]
        pub fn create(_: &Path) -> Result<(Reader, Writer), CoreError> {
            let pages = Self::default();
            Ok((pages.clone(), pages))
        }

        pub fn write(
            &mut self,
            mut at: u64,
            mut bytes: &[u8],
            playing: u64,
            parts: &mut Arrived,
        ) -> Result<(), CoreError> {
            let mut pages = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            while !bytes.is_empty() {
                let start = at / PAGE * PAGE;
                let offset = (at - start) as usize;
                let n = bytes.len().min(PAGE as usize - offset);
                if !pages.iter().any(|p| p.start == start) {
                    if pages.len() == LIMIT {
                        // Spare the working set on backwards seeks and during index reads.
                        let victim = pages
                            .iter()
                            .position(|p| p.start.abs_diff(playing) > 4 * 1024 * 1024)
                            .unwrap_or(0);
                        if let Some(old) = pages.remove(victim) {
                            evict(parts, old.start);
                        }
                    }
                    pages.push_back(Page {
                        start,
                        bytes: vec![0; PAGE as usize].into_boxed_slice(),
                    });
                }
                let page = pages
                    .iter_mut()
                    .find(|p| p.start == start)
                    .ok_or_else(|| CoreError::new(ErrorCode::Internal, "lost an audio buffer page"))?;
                page.bytes[offset..offset + n].copy_from_slice(&bytes[..n]);
                parts.insert(at..at + n as u64);
                at += n as u64;
                bytes = &bytes[n..];
            }
            Ok(())
        }

        #[cfg(target_family = "wasm")]
        pub fn can_buffer_whole(&self, _: Option<u64>) -> bool {
            false
        }

        #[cfg(target_family = "wasm")]
        pub fn finish(&self, _: &mut Arrived) {}

        pub fn read(&mut self, at: u64, out: &mut [u8]) -> io::Result<usize> {
            let pages = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let start = at / PAGE * PAGE;
            let page = pages
                .iter()
                .find(|p| p.start == start)
                .ok_or(io::ErrorKind::WouldBlock)?;
            let offset = (at - start) as usize;
            let n = out.len().min(PAGE as usize - offset);
            out[..n].copy_from_slice(&page.bytes[offset..offset + n]);
            Ok(n)
        }
    }

    fn evict(parts: &mut Arrived, start: u64) {
        let end = start.saturating_add(PAGE);
        let old = std::mem::take(&mut parts.parts);
        for part in old {
            if part.start < start {
                parts.parts.push(part.start..part.end.min(start));
            }
            if part.end > end {
                parts.parts.push(part.start.max(end)..part.end);
            }
        }
    }
}
