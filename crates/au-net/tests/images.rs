//! The cover cache serves bucketed covers from content-addressed files, shares fetches and refuses bombs.
#![cfg(test)]

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use au_contracts::engine::CoverData;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::CoverId;
use au_contracts::platform::{FileInfo, Files};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::images::{CoverFetch, Covers, Rgba, decode};
use au_testkit::{FakeFiles, FakeRuntime};
use futures_util::future::join_all;
use image::codecs::gif::{GifEncoder, Repeat};
use image::codecs::jpeg::JpegEncoder;
use image::{Delay, DynamicImage, Frame, ImageEncoder, RgbaImage};
use tokio::sync::Notify;

fn picture(width: u32, height: u32, seed: u8) -> Vec<u8> {
    let mut image = RgbaImage::new(width, height);
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        let r = ((x * 7 + y * 3 + u32::from(seed)) % 256) as u8;
        let g = ((x * 5 + y * 11 + u32::from(seed) * 2) % 256) as u8;
        let b = ((x * 13 + y * 17 + u32::from(seed) * 3) % 256) as u8;
        *pixel = image::Rgba([r, g, b, 255]);
    }
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(image)
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, 85))
        .expect("test picture encodes");
    out
}

fn pixel(image: &Rgba, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * image.width + x) * 4) as usize;
    [
        image.pixels[at],
        image.pixels[at + 1],
        image.pixels[at + 2],
        image.pixels[at + 3],
    ]
}

struct StaticFetch {
    calls: Arc<AtomicUsize>,
    bytes: Arc<Vec<u8>>,
    error: Option<CoreError>,
    delay_ms: u64,
    rt: Arc<FakeRuntime>,
}

impl CoverFetch for StaticFetch {
    fn fetch(&self, _id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let bytes = self.bytes.clone();
        let error = self.error.clone();
        let rt = self.rt.clone();
        let delay = self.delay_ms;
        Box::pin(async move {
            if delay > 0 {
                rt.sleep_ms(delay).await;
            }
            match error {
                Some(error) => Err(error),
                None => Ok((*bytes).clone()),
            }
        })
    }
}

struct ByIdFetch {
    calls: Arc<AtomicUsize>,
    images: Arc<BTreeMap<i64, Vec<u8>>>,
}

impl CoverFetch for ByIdFetch {
    fn fetch(&self, id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let image = self.images.get(&id.0).cloned();
        Box::pin(async move {
            match image {
                Some(bytes) => Ok(bytes),
                None => Err(CoreError::new(ErrorCode::NotFound, "no cover")),
            }
        })
    }
}

struct ControlledFetch {
    calls: Arc<AtomicUsize>,
    dropped: Arc<AtomicBool>,
    gate: Arc<Notify>,
    bytes: Arc<Vec<u8>>,
}

impl CoverFetch for ControlledFetch {
    fn fetch(&self, _id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let dropped = self.dropped.clone();
        let gate = self.gate.clone();
        let bytes = self.bytes.clone();
        Box::pin(async move {
            struct OnDrop(Arc<AtomicBool>);
            impl Drop for OnDrop {
                fn drop(&mut self) {
                    self.0.store(true, Ordering::SeqCst);
                }
            }
            let _guard = OnDrop(dropped);
            gate.notified().await;
            Ok((*bytes).clone())
        })
    }
}

struct GatedFiles {
    inner: Arc<FakeFiles>,
    gate: Arc<Notify>,
    block_next_read: AtomicBool,
}

impl GatedFiles {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            inner: FakeFiles::new(),
            gate: Arc::new(Notify::new()),
            block_next_read: AtomicBool::new(false),
        })
    }
}

impl Files for GatedFiles {
    fn read<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        let inner = self.inner.clone();
        let gate = self.gate.clone();
        let block = self.block_next_read.swap(false, Ordering::SeqCst);
        Box::pin(async move {
            if block {
                gate.notified().await;
            }
            inner.read(path).await
        })
    }

    fn read_at<'a>(&'a self, path: &'a str, start: u64, len: u32) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        self.inner.read_at(path, start, len)
    }

    fn write<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<(), CoreError>> {
        self.inner.write(path, bytes)
    }

    fn append<'a>(&'a self, path: &'a str, bytes: Vec<u8>) -> BoxFut<'a, Result<u64, CoreError>> {
        self.inner.append(path, bytes)
    }

    fn rename<'a>(&'a self, from: &'a str, to: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        self.inner.rename(from, to)
    }

    fn remove<'a>(&'a self, path: &'a str) -> BoxFut<'a, Result<(), CoreError>> {
        self.inner.remove(path)
    }

    fn list<'a>(&'a self, folder: &'a str) -> BoxFut<'a, Result<Vec<FileInfo>, CoreError>> {
        self.inner.list(folder)
    }
}

fn poll_once<F: Future>(future: Pin<&mut F>) -> Poll<F::Output> {
    let mut context = Context::from_waker(Waker::noop());
    future.poll(&mut context)
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 == 1 {
                crc = (crc >> 1) ^ 0xedb8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(kind);
    body.extend_from_slice(data);
    let mut out = Vec::new();
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32(&body).to_be_bytes());
    out
}

fn huge_png() -> Vec<u8> {
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&30_000u32.to_be_bytes());
    ihdr.extend_from_slice(&30_000u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = Vec::new();
    png.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    png.extend_from_slice(&chunk(b"IHDR", &ihdr));
    png.extend_from_slice(&chunk(b"IEND", &[]));
    png
}

fn endless_gif() -> Vec<u8> {
    let mut gif = Vec::new();
    gif.extend_from_slice(b"GIF89a");
    gif.extend_from_slice(&30_000u16.to_le_bytes());
    gif.extend_from_slice(&30_000u16.to_le_bytes());
    gif.extend_from_slice(&[0, 0, 0]);
    gif.extend_from_slice(&[0x21, 0xFF, 0x0B]);
    gif.extend_from_slice(b"NETSCAPE2.0");
    gif.extend_from_slice(&[0x03, 0x01, 0x00, 0x00, 0x00]);
    gif.extend_from_slice(&[0x2C, 0, 0, 0, 0]);
    gif.extend_from_slice(&30_000u16.to_le_bytes());
    gif.extend_from_slice(&30_000u16.to_le_bytes());
    gif.push(0);
    gif
}

#[test]
fn sizes_are_bucketed() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(StaticFetch {
        calls,
        bytes: Arc::new(picture(1024, 64, 3)),
        error: None,
        delay_ms: 0,
        rt: rt.clone(),
    });
    let covers = Covers::new(files.clone(), "/cache/covers".into(), fetch, rt.clone());
    let asked = |px: u32| -> CoverData { rt.block_on(covers.get(CoverId(1), px)).expect("cover is served") };
    assert_eq!(asked(200), asked(256), "200 px asks for the 256 bucket");
    for (px, bucket) in [
        (1, 64),
        (64, 64),
        (65, 128),
        (129, 256),
        (257, 512),
        (513, 1024),
        (5000, 1024),
    ] {
        let data = asked(px);
        match data {
            CoverData::Path(path) => {
                let bytes = rt.block_on(files.read(&path)).expect("bucket is readable");
                let image = decode(&bytes, 4096).expect("bucket is a valid picture");
                assert_eq!(image.width, bucket, "{px} px asks for the {bucket} bucket");
            }
            other => panic!("native cover returns a path, got {other:?}"),
        }
    }
}

#[test]
fn ten_requests_one_fetch() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(StaticFetch {
        calls: calls.clone(),
        bytes: Arc::new(picture(40, 40, 2)),
        error: None,
        delay_ms: 20,
        rt: rt.clone(),
    });
    let covers = Covers::new(files, "/cache/covers".into(), fetch, rt.clone());
    let requests: Vec<_> = (0..10).map(|_| covers.get(CoverId(7), 256)).collect();
    let answers = rt.block_on(join_all(requests));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let first_path = match &answers[0] {
        Ok(CoverData::Path(path)) => path.clone(),
        other => panic!("unexpected answer: {other:?}"),
    };
    for answer in &answers {
        match answer {
            Ok(CoverData::Path(path)) => assert_eq!(path, &first_path),
            other => panic!("unexpected answer: {other:?}"),
        }
    }
}

#[test]
fn one_caller_giving_up_keeps_the_fetch_for_the_other() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let gate = Arc::new(Notify::new());
    let fetch = Arc::new(ControlledFetch {
        calls: calls.clone(),
        dropped: dropped.clone(),
        gate: gate.clone(),
        bytes: Arc::new(picture(24, 24, 1)),
    });
    let covers = Covers::new(files, "/cache/covers".into(), fetch, rt);
    let mut first = Box::pin(covers.get(CoverId(1), 256));
    let mut second = Box::pin(covers.get(CoverId(1), 256));
    assert!(matches!(poll_once(first.as_mut()), Poll::Pending));
    assert!(matches!(poll_once(second.as_mut()), Poll::Pending));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    drop(first);
    assert!(
        !dropped.load(Ordering::SeqCst),
        "the remaining caller keeps the fetch alive"
    );
    gate.notify_one();
    let result = match poll_once(second.as_mut()) {
        Poll::Ready(result) => result,
        Poll::Pending => panic!("the remaining caller did not get the answer"),
    };
    assert!(matches!(result, Ok(CoverData::Path(_))));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[test]
fn all_callers_giving_up_cancels_the_fetch() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let dropped = Arc::new(AtomicBool::new(false));
    let gate = Arc::new(Notify::new());
    let fetch = Arc::new(ControlledFetch {
        calls: calls.clone(),
        dropped: dropped.clone(),
        gate,
        bytes: Arc::new(picture(24, 24, 1)),
    });
    let covers = Covers::new(files, "/cache/covers".into(), fetch, rt);
    let mut first = Box::pin(covers.get(CoverId(1), 256));
    let mut second = Box::pin(covers.get(CoverId(1), 256));
    assert!(matches!(poll_once(first.as_mut()), Poll::Pending));
    assert!(matches!(poll_once(second.as_mut()), Poll::Pending));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    drop(first);
    assert!(!dropped.load(Ordering::SeqCst));
    drop(second);
    assert!(
        dropped.load(Ordering::SeqCst),
        "the provider future is dropped when nobody waits"
    );
}

#[test]
fn same_picture_stored_once() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(StaticFetch {
        calls,
        bytes: Arc::new(picture(48, 48, 4)),
        error: None,
        delay_ms: 0,
        rt: rt.clone(),
    });
    let covers = Covers::new(files.clone(), "/cache/covers".into(), fetch, rt.clone());
    let first = rt.block_on(covers.get(CoverId(1), 256)).expect("first cover");
    let second = rt.block_on(covers.get(CoverId(2), 256)).expect("second cover");
    assert_eq!(first, second);
    let pictures: Vec<String> = files
        .paths()
        .into_iter()
        .filter(|path| !path.contains("/index/"))
        .collect();
    assert_eq!(pictures.len(), 2, "one original and one resized picture: {pictures:?}");
    assert!(
        pictures
            .iter()
            .all(|path| path.ends_with(".orig") || path.ends_with(".jpg"))
    );
}

#[test]
fn bombs_are_refused() {
    let png = huge_png();
    assert!(png.len() < 1024);
    assert_eq!(
        decode(&png, 8192).err().map(|error| error.code),
        Some(ErrorCode::InvalidInput)
    );
    let gif = endless_gif();
    assert!(gif.len() < 1024);
    assert_eq!(
        decode(&gif, 8192).err().map(|error| error.code),
        Some(ErrorCode::InvalidInput)
    );
    let small = picture(16, 16, 9);
    assert!(decode(&small, 8192).is_ok());
}

#[test]
fn missing_cover_is_remembered() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(StaticFetch {
        calls: calls.clone(),
        bytes: Arc::new(Vec::new()),
        error: Some(CoreError::new(ErrorCode::NotFound, "no cover")),
        delay_ms: 0,
        rt: rt.clone(),
    });
    let covers = Covers::new(files, "/cache/covers".into(), fetch, rt.clone());
    let attempt = || match rt.block_on(covers.get(CoverId(9), 200)) {
        Err(error) => error.code,
        Ok(_) => panic!("a missing cover is not returned"),
    };
    assert_eq!(attempt(), ErrorCode::NotFound);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    rt.advance_ms(3_599_999);
    assert_eq!(attempt(), ErrorCode::NotFound);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    rt.advance_ms(1);
    assert_eq!(attempt(), ErrorCode::NotFound);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn damaged_cache_is_fetched_again() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let source = picture(32, 32, 5);
    let fetch = Arc::new(StaticFetch {
        calls: calls.clone(),
        bytes: Arc::new(source.clone()),
        error: None,
        delay_ms: 0,
        rt: rt.clone(),
    });
    let covers = Covers::new(files.clone(), "/cache/covers".into(), fetch, rt.clone());
    let first = rt.block_on(covers.get(CoverId(5), 256)).expect("first cover");
    let bucket_path = match first {
        CoverData::Path(path) => path,
        other => panic!("native cover returns a path, got {other:?}"),
    };
    let original_path = files
        .paths()
        .into_iter()
        .find(|path| !path.contains("/index/") && path.ends_with(".orig"))
        .expect("the original is stored");
    assert_eq!(
        rt.block_on(covers.original(CoverId(5))).expect("cached original"),
        source
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    rt.block_on(files.write(&bucket_path, b"not a picture".to_vec()))
        .expect("damaged bucket is written");
    let second = rt
        .block_on(covers.get(CoverId(5), 256))
        .expect("damaged bucket is replaced");
    assert_eq!(second, CoverData::Path(bucket_path.clone()));
    let bytes = rt
        .block_on(files.read(&bucket_path))
        .expect("repaired bucket is readable");
    assert_eq!(decode(&bytes, 4096).expect("repaired bucket decodes").width, 32);
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the intact original regenerates the bucket"
    );

    rt.block_on(files.write(&bucket_path, vec![0; 8]))
        .expect("damaged bucket is written");
    rt.block_on(files.write(&original_path, vec![1; 8]))
        .expect("damaged original is written");
    let third = rt
        .block_on(covers.get(CoverId(5), 256))
        .expect("damaged cache is fetched again");
    assert_eq!(third, CoverData::Path(bucket_path.clone()));
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let bytes = rt
        .block_on(files.read(&bucket_path))
        .expect("refetched bucket is readable");
    assert_eq!(decode(&bytes, 4096).expect("refetched bucket decodes").width, 32);

    rt.block_on(files.write(&original_path, vec![2; 8]))
        .expect("damaged original is written");
    let original = rt
        .block_on(covers.original(CoverId(5)))
        .expect("damaged original is fetched again");
    assert_eq!(original, source);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

#[test]
fn exif_orientation_is_applied() {
    let mut image = RgbaImage::new(16, 8);
    for (x, _, pixel) in image.enumerate_pixels_mut() {
        *pixel = if x < 8 {
            image::Rgba([220, 30, 30, 255])
        } else {
            image::Rgba([30, 30, 220, 255])
        };
    }
    let mut exif = Vec::new();
    exif.extend_from_slice(b"II*\0");
    exif.extend_from_slice(&8u32.to_le_bytes());
    exif.extend_from_slice(&1u16.to_le_bytes());
    exif.extend_from_slice(&0x0112u16.to_le_bytes());
    exif.extend_from_slice(&3u16.to_le_bytes());
    exif.extend_from_slice(&1u32.to_le_bytes());
    exif.extend_from_slice(&6u16.to_le_bytes());
    exif.extend_from_slice(&0u16.to_le_bytes());
    exif.extend_from_slice(&0u32.to_le_bytes());
    let mut out = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut out, 90);
    encoder.set_exif_metadata(exif).expect("exif is supported");
    DynamicImage::ImageRgba8(image)
        .write_with_encoder(encoder)
        .expect("jpeg encodes");
    let decoded = decode(&out, 64).expect("jpeg decodes");
    assert_eq!(
        (decoded.width, decoded.height),
        (8, 16),
        "orientation 6 turns the picture"
    );
    let top = pixel(&decoded, 4, 2);
    let bottom = pixel(&decoded, 4, 13);
    assert!(top[0] > top[2] + 60, "the top stays red: {top:?}");
    assert!(bottom[2] > bottom[0] + 60, "the bottom stays blue: {bottom:?}");
}

#[test]
fn moving_picture_keeps_its_first_frame() {
    let mut first = RgbaImage::new(4, 4);
    for pixel in first.pixels_mut() {
        *pixel = image::Rgba([250, 20, 20, 255]);
    }
    let mut second = RgbaImage::new(4, 4);
    for pixel in second.pixels_mut() {
        *pixel = image::Rgba([20, 20, 250, 255]);
    }
    let mut out = Vec::new();
    {
        let mut encoder = GifEncoder::new(&mut out);
        encoder.set_repeat(Repeat::Infinite).expect("repeat is set");
        encoder
            .encode_frame(Frame::from_parts(first, 0, 0, Delay::from_numer_denom_ms(10, 1)))
            .expect("first frame encodes");
        encoder
            .encode_frame(Frame::from_parts(second, 0, 0, Delay::from_numer_denom_ms(10, 1)))
            .expect("second frame encodes");
    }
    let decoded = decode(&out, 64).expect("gif decodes");
    assert_eq!((decoded.width, decoded.height), (4, 4));
    let first_pixel = pixel(&decoded, 0, 0);
    assert!(
        first_pixel[0] > 150 && first_pixel[2] < 100,
        "the first frame is the red one: {first_pixel:?}"
    );
}

#[test]
fn trim_keeps_what_was_used_last() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut images = BTreeMap::new();
    images.insert(1, picture(40, 40, 5));
    images.insert(2, picture(40, 40, 6));
    let fetch = Arc::new(ByIdFetch {
        calls,
        images: Arc::new(images),
    });
    let covers = Covers::new(files.clone(), "/cache/covers".into(), fetch, rt.clone());
    let first = rt.block_on(covers.get(CoverId(1), 256)).expect("first cover");
    rt.advance_ms(10);
    let second = rt.block_on(covers.get(CoverId(2), 256)).expect("second cover");
    rt.advance_ms(10);
    let first_again = rt.block_on(covers.get(CoverId(1), 256)).expect("first cover again");
    assert_eq!(first, first_again);
    let first_path = match &first {
        CoverData::Path(path) => path.clone(),
        other => panic!("native cover returns a path, got {other:?}"),
    };
    let second_path = match &second {
        CoverData::Path(path) => path.clone(),
        other => panic!("native cover returns a path, got {other:?}"),
    };
    assert_ne!(first_path, second_path);
    let first_bytes = rt.block_on(files.read(&first_path)).expect("first bucket is readable");
    covers.trim(first_bytes.len() as u64);
    rt.run_until_idle();
    assert!(
        rt.block_on(files.read(&first_path)).is_ok(),
        "the bucket used last stays"
    );
    assert!(
        rt.block_on(files.read(&second_path)).is_err(),
        "the bucket used before it is trimmed"
    );
    let bytes = rt.block_on(files.read(&first_path)).expect("kept bucket is readable");
    assert_eq!(decode(&bytes, 4096).expect("kept bucket decodes").width, 40);
}

#[test]
fn trim_never_deletes_a_file_being_read() {
    let rt = FakeRuntime::new();
    let files = GatedFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(StaticFetch {
        calls,
        bytes: Arc::new(picture(32, 32, 7)),
        error: None,
        delay_ms: 0,
        rt: rt.clone(),
    });
    let covers = Covers::new(files.clone(), "/cache/covers".into(), fetch, rt.clone());
    let first = rt.block_on(covers.get(CoverId(3), 256)).expect("cover is filled");
    let path = match first {
        CoverData::Path(path) => path,
        other => panic!("native cover returns a path, got {other:?}"),
    };
    files.block_next_read.store(true, Ordering::SeqCst);
    let mut reading = Box::pin(covers.get(CoverId(3), 256));
    assert!(matches!(poll_once(reading.as_mut()), Poll::Pending));
    covers.trim(0);
    rt.run_until_idle();
    assert!(
        rt.block_on(files.inner.read(&path)).is_ok(),
        "a file being read stays during trim"
    );
    files.gate.notify_one();
    let done = match poll_once(reading.as_mut()) {
        Poll::Ready(result) => result.expect("the read completes"),
        Poll::Pending => panic!("the read did not resume"),
    };
    assert_eq!(done, CoverData::Path(path.clone()));
    drop(reading);
    covers.trim(0);
    rt.run_until_idle();
    assert!(
        rt.block_on(files.inner.read(&path)).is_err(),
        "after the read ends trim removes it"
    );
}

#[test]
fn cached_256_comes_back_within_two_milliseconds() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(StaticFetch {
        calls,
        bytes: Arc::new(picture(256, 32, 8)),
        error: None,
        delay_ms: 0,
        rt: rt.clone(),
    });
    let covers = Covers::new(files, "/cache/covers".into(), fetch, rt.clone());
    rt.block_on(covers.get(CoverId(4), 256)).expect("first cover");
    let mut fastest = Duration::from_secs(1);
    for _ in 0..10 {
        let started = Instant::now();
        rt.block_on(covers.get(CoverId(4), 256)).expect("cached cover");
        fastest = fastest.min(started.elapsed());
    }
    assert!(fastest < Duration::from_millis(2), "the cached cover took {fastest:?}");
}

#[test]
fn prune_across_restarts_protects_shared_and_newer_hashes() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fetch = Arc::new(ByIdFetch {
        calls: calls.clone(),
        images: Arc::new(BTreeMap::from([
            (1, picture(40, 40, 1)),
            (2, picture(40, 40, 1)),
            (3, picture(40, 40, 3)),
            (4, picture(40, 40, 4)),
        ])),
    });
    let cache = || Covers::new(files.clone(), "/cache/covers".into(), fetch.clone(), rt.clone());
    let covers = cache();
    for id in 1..=4 {
        rt.block_on(covers.get(CoverId(id), 64)).unwrap();
    }
    drop(covers);
    let covers = cache();
    rt.block_on(covers.prune(3, &[CoverId(2)].into_iter().collect()));
    let paths = files.paths();
    assert_eq!(paths.iter().filter(|path| path.ends_with(".jpg")).count(), 2);
    assert_eq!(
        paths
            .iter()
            .filter(|path| path.ends_with(".orig") && !path.contains("/index/"))
            .count(),
        2
    );
    for id in [2, 4] {
        rt.block_on(covers.get(CoverId(id), 64)).unwrap();
    }
    assert_eq!(calls.load(Ordering::SeqCst), 4);
    rt.block_on(covers.get(CoverId(3), 64)).unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 5);
}

#[test]
fn collages_fill_a_square_and_refuse_bad_inputs() {
    use au_net::images::collage;
    let images: Vec<_> = (1..=5).map(|n| picture(21, 16, n)).collect();
    for n in 2..=4 {
        let image = decode(&collage(&images[..n]).unwrap(), 512).unwrap();
        assert_eq!((image.width, image.height), (512, 512));
        assert!(pixel(&image, 500, 500)[0] > 10);
    }
    assert!(collage(&images).is_err());
    assert!(collage(&[vec![], images[0].clone()]).is_err());
}

#[test]
fn malformed_images_are_never_published_as_originals() {
    let rt = FakeRuntime::new();
    for data in [b"<html>invalid</html>".to_vec(), picture(20, 20, 1)[..100].to_vec()] {
        let files = FakeFiles::new();
        let fetch = Arc::new(StaticFetch {
            calls: Arc::default(),
            bytes: Arc::new(data),
            error: None,
            delay_ms: 0,
            rt: rt.clone(),
        });
        let cache = Covers::new(files.clone(), "/cache/covers".into(), fetch, rt.clone());
        assert!(rt.block_on(cache.original(CoverId(10))).is_err());
        assert!(files.paths().is_empty());
    }
}
