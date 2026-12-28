//! Real loopback requests, with bandwidth and outages on the same clock as the audio device.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use au_audio::backend::RustAudio;
use au_audio::bytes::Streams;
use au_audio::output::NullSink;
use au_contracts::audio::{AudioBackend, AudioEvent, DspSettings, PlayItem, PlayToken};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::model::{AudioFormat, Codec, ReplayGain, Trim};
use au_contracts::platform::Private;
use au_contracts::provider::{Header, StreamSource};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{BodyStream, Net, NetConfig, Request, Transport, TransportRequest};
use au_testkit::audio_files::wav;
use au_testkit::{FakeEars, FakeRuntime, FixtureServer, Route, START};
use futures_util::{StreamExt, stream};

const TOKEN: PlayToken = PlayToken(1);
const TAG: &str = "\"first\"";

// Keep the fake clock still while the loopback socket itself is making progress.
#[derive(Clone, Default)]
struct Socket(Arc<AtomicUsize>);

impl Socket {
    async fn wait<T>(&self, work: impl Future<Output = T>) -> T {
        struct Pending<'a>(&'a AtomicUsize);
        impl Drop for Pending<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::Relaxed);
            }
        }
        self.0.fetch_add(1, Ordering::Relaxed);
        let _pending = Pending(&self.0);
        work.await
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Link {
    Normal,
    Timed,
    Slow,
    Stall,
    Sequential,
    Html,
    Expire,
    Replace,
    Resize,
}

struct Paced {
    net: Arc<Net>,
    rt: Arc<FakeRuntime>,
    socket: Socket,
    link: Link,
}

impl Transport for Paced {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async move {
            let mut req = Request::get(request.url, request.service);
            req.headers = request.headers;
            let again = req.headers.contains("if-range");
            if self.link == Link::Expire && self.rt.unix_ms() >= START + 500 {
                req.url.set_path("/expired");
            }
            self.rt.sleep_ms(80).await;
            let body = self.socket.wait(self.net.open(req)).await?;
            let mut headers = body.headers().clone();
            if self.link == Link::Timed {
                headers.insert("x-content-duration", "60.024");
            }
            if self.link == Link::Html {
                headers.insert("content-type", "application/xhtml+xml");
            }
            if again && self.link == Link::Replace {
                headers.insert("etag", "\"second\"");
            }
            if again && self.link == Link::Resize {
                let (range, _) = headers
                    .get("content-range")
                    .expect("range")
                    .split_once('/')
                    .expect("extent");
                headers.insert("content-range", format!("{range}/5000000"));
            }
            let status = body.status();
            let url = body.url().clone();
            let socket = self.socket.clone();
            let rt = self.rt.clone();
            let stall = self.link == Link::Stall;
            let bytes_per_ms = if self.link == Link::Slow { 48 } else { 250 };
            let state = (body, Vec::<u8>::new().into_iter(), 0, false);
            let chunks = stream::unfold(state, move |(mut body, mut pending, sent, paused)| {
                let socket = socket.clone();
                let rt = rt.clone();
                async move {
                    if pending.as_slice().is_empty() {
                        match socket.wait(body.next()).await? {
                            Ok(bytes) => pending = bytes.into_iter(),
                            Err(error) => return Some((Err(error), (body, pending, sent, paused))),
                        }
                    }
                    let chunk: Vec<_> = pending.by_ref().take(16_000).collect();
                    let n = chunk.len();
                    // Two megabits per second. Pause once, after at least a second of PCM.
                    rt.sleep_ms(n.div_ceil(bytes_per_ms) as u64).await;
                    let pause = stall && !paused && sent >= 96_000;
                    if pause {
                        rt.sleep_ms(8_000).await;
                    }
                    Some((Ok(chunk), (body, pending, sent + n, paused || pause)))
                }
            });
            Ok(BodyStream::from_stream(status, url, headers, chunks))
        })
    }
}

struct Player {
    audio: Arc<dyn AudioBackend>,
    rt: Arc<FakeRuntime>,
    device: NullSink,
    ears: Arc<FakeEars>,
    socket: Socket,
    server: FixtureServer,
    spill: tempfile::TempDir,
    item: PlayItem,
}

fn sample(i: usize) -> f32 {
    // Nonzero, varying markers make dropped and repeated samples visible across a stall.
    ((i * 37 % 997) + 1) as f32 / 2048.0
}

fn wave(seconds: usize) -> Vec<u8> {
    wav(&(0..seconds * 48_000).map(sample).collect::<Vec<_>>(), 48_000, 1)
}

impl Player {
    async fn new(bytes: Vec<u8>, codec: Codec, link: Link) -> Self {
        Self::with(bytes, codec, link, false).await
    }

    /// `whole`: where data costs nothing.
    async fn with(bytes: Vec<u8>, codec: Codec, link: Link, whole: bool) -> Self {
        Self::using(bytes, codec, link, whole, None).await
    }

    async fn using(
        bytes: Vec<u8>,
        codec: Codec,
        link: Link,
        whole: bool,
        memory: Option<Arc<au_audio::bytes::SongCache>>,
    ) -> Self {
        let server = FixtureServer::start(vec![
            Route::new("/track", bytes).header("ETag", TAG),
            Route::new("/expired", Vec::new()).status(403),
        ])
        .await;
        let rt = FakeRuntime::new();
        let socket = Socket::default();
        let cfg = NetConfig {
            transport: Some(Arc::new(Paced {
                net: Net::new(NetConfig::new(), rt.clone()),
                rt: rt.clone(),
                socket: socket.clone(),
                link,
            })),
            ..Default::default()
        };
        let spill = tempfile::tempdir().expect("spill");
        let mut streams = Streams::new(Net::new(cfg, rt.clone()), spill.path().into(), rt.clone());
        if whole {
            streams = streams.whole(Arc::default());
        }
        if let Some(cache) = memory {
            streams = streams.in_memory(cache, TOKEN);
        }
        let device = NullSink::with_format(rt.clone(), 48_000, 1);
        let audio = RustAudio::new(rt.clone(), Box::new(device.clone()), Arc::new(streams));
        let ears = FakeEars::new();
        audio.start(ears.clone());
        audio.set_dsp(DspSettings {
            volume: 1.0,
            ..Default::default()
        });
        let format = AudioFormat {
            codec,
            sample_rate_hz: Some(48_000),
            bit_depth: Some(16),
            channels: Some(1),
            bitrate_kbps: Some(768),
        };
        let item = PlayItem {
            token: TOKEN,
            track: TrackId(1),
            source: StreamSource::Http {
                url: Private::new(format!("{}/track?private=hidden", server.url())),
                headers: vec![Header {
                    name: "X-Test".into(),
                    value: Private::new("secret"),
                }],
                supports_range: link != Link::Sequential,
                content_length: None,
                expires_at: (link == Link::Expire).then_some(START + 500),
                format,
            },
            format,
            gain: ReplayGain::default(),
            trim: Trim::default(),
            duration_ms: 0,
            album: None,
            mix: None,
        };
        audio.load(item.clone(), 0, true);
        Self {
            audio,
            rt,
            device,
            ears,
            socket,
            server,
            spill,
            item,
        }
    }

    async fn after(&self, ms: u64) -> Vec<AudioEvent> {
        let until = self.rt.mono_ms() + ms;
        loop {
            self.rt.run_until_idle();
            for turn in 0..100_000 {
                if self.socket.0.load(Ordering::Relaxed) == 0 {
                    break;
                }
                assert!(turn < 99_999, "loopback stopped responding");
                tokio::task::yield_now().await;
                self.rt.run_until_idle();
            }
            if self.rt.mono_ms() == until {
                return self.ears.take();
            }
            self.rt.advance_ms((until - self.rt.mono_ms()).min(5));
        }
    }

    async fn playing(link: Link) -> Self {
        let p = Self::new(wave(50), Codec::Wav, link).await;
        let events = p.after(700).await;
        assert!(events.contains(&AudioEvent::Started { token: TOKEN }), "{events:?}");
        assert!(p.device.recorded().iter().any(|&s| s > 0.1));
        p
    }
}

// Fixed 4096-sample blocks, mono 16-bit verbatim subframes. No encoder or large fixture on disk.
fn long_flac() -> Vec<u8> {
    const BLOCKS: u64 = 4_900;
    let mut file = Vec::with_capacity(41_000_000);
    file.extend(b"fLaC\x80\0\0\x22\x10\0\x10\0");
    file.extend([0; 6]);
    file.extend(((48_000_u64 << 44) | (15 << 36) | (BLOCKS * 4096)).to_be_bytes());
    file.extend([0; 16]);
    let pcm: Vec<_> = (0..4096)
        .flat_map(|i| ((sample(i) * 32767.0) as i16).to_be_bytes())
        .collect();
    let table: [u16; 256] = std::array::from_fn(|i| {
        (0..8).fold((i as u16) << 8, |c, _| {
            (c << 1) ^ if c & 0x8000 == 0 { 0 } else { 0x8005 }
        })
    });
    for i in 0..BLOCKS {
        let start = file.len();
        file.extend([0xff, 0xf8, 0xca, 0x08]);
        let number = char::from_u32(i as u32).expect("small block number");
        file.extend(number.encode_utf8(&mut [0; 4]).as_bytes());
        let header = file[start..].iter().fold(0_u8, |crc, &b| {
            (0..8).fold(crc ^ b, |c, _| (c << 1) ^ if c & 128 == 0 { 0 } else { 7 })
        });
        file.extend([header, 2]);
        file.extend_from_slice(&pcm);
        let crc = file[start..]
            .iter()
            .fold(0_u16, |c, &b| (c << 8) ^ table[usize::from((c >> 8) as u8 ^ b)]);
        file.extend(crc.to_be_bytes());
    }
    assert!(file.len() >= 40_000_000);
    file
}

#[tokio::test]
async fn starts_before_the_download_ends() {
    let p = Player::new(long_flac(), Codec::Flac, Link::Normal).await;
    let events = p.after(700).await;
    assert!(events.contains(&AudioEvent::Started { token: TOKEN }), "{events:?}");
    assert!(p.device.recorded().iter().any(|&s| s > 0.1));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, AudioEvent::Stored { .. } | AudioEvent::Failed { .. }))
    );
    assert_eq!(p.server.requests()[0].header("X-Test"), Some("secret"));
}

#[tokio::test]
async fn seek_to_90_percent() {
    let p = Player::playing(Link::Normal).await;
    let before = p.device.recorded().len();
    p.audio.seek(TOKEN, 45_000, 1);
    let events = p.after(580).await;
    let requests = p.server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("If-Range"), Some(TAG));
    assert!(requests[1].header("Range").expect("range").starts_with("bytes=43"));
    assert!(events.iter().any(|e| matches!(
        e,
        AudioEvent::Position {
            seq: 1,
            ms: 45000..,
            ..
        }
    )));
    assert!(p.device.recorded()[before + 240..].iter().any(|&s| s > 0.1));
}

#[tokio::test]
async fn seek_back_is_local() {
    let p = Player::playing(Link::Normal).await;
    p.after(1_000).await;
    p.audio.seek(TOKEN, 45_000, 1);
    p.after(500).await;
    let count = p.server.requests().len();
    let before = p.device.recorded().len();
    p.audio.seek(TOKEN, 120, 2);
    p.after(70).await;
    assert_eq!(p.server.requests().len(), count);
    let pcm = p.device.recorded();
    assert!(pcm.len() >= before + 48 * 50);
    for (i, &s) in pcm[before..].iter().enumerate().skip(240) {
        assert!((s - sample(120 * 48 + i)).abs() < 1e-3);
    }
}

#[tokio::test]
async fn buffered_parts_are_told() {
    let p = Player::playing(Link::Normal).await;
    p.audio.seek(TOKEN, 45_000, 1);
    let events = p.after(1_200).await;
    assert!(events.iter().any(|e| matches!(e, AudioEvent::Buffered { spans, .. }
        if spans.len() == 2 && spans[0].start_ms == 0 && spans[0].end_ms < spans[1].start_ms
            && spans[1].start_ms <= 45_000 && spans[1].end_ms > 45_000)));
}

#[tokio::test]
async fn stall_then_resume() {
    let p = Player::new(wave(4), Codec::Wav, Link::Stall).await;
    p.after(700).await;
    let stalled = p.after(7_500).await;
    assert!(
        stalled.contains(&AudioEvent::Waiting { token: TOKEN, on: true }),
        "{stalled:?}"
    );
    let before = p.device.recorded();
    assert!(before[24_000..].iter().any(|&s| s > 0.1));
    assert!(before.ends_with(&[0.0; 480]));
    let later = p.after(5_000).await;
    assert!(later.contains(&AudioEvent::Waiting {
        token: TOKEN,
        on: false
    }));
    assert!(later.contains(&AudioEvent::Ended {
        token: TOKEN,
        heard_ms: 4_000
    }));
    let pcm: Vec<_> = p.device.recorded().into_iter().filter(|&s| s != 0.0).collect();
    assert_eq!(pcm.len(), 4 * 48_000);
    for (i, &s) in pcm.iter().enumerate() {
        assert!((s - sample(i)).abs() < 1e-3, "sample {i}");
    }
}

#[tokio::test]
async fn server_without_ranges() {
    let p = Player::playing(Link::Sequential).await;
    p.audio.seek(TOKEN, 5_000, 1);
    let waiting = p.after(400).await;
    assert!(waiting.contains(&AudioEvent::Waiting { token: TOKEN, on: true }));
    let later = p.after(2_500).await;
    assert!(later.contains(&AudioEvent::Waiting {
        token: TOKEN,
        on: false
    }));
    assert!(
        later
            .iter()
            .any(|e| matches!(e, AudioEvent::Position { seq: 1, ms: 5100.., .. }))
    );
    assert_eq!(p.server.requests().len(), 1);
    assert!(p.server.requests()[0].header("Range").is_none());
}

#[tokio::test]
async fn memory_stream_replays_without_spilling_and_survives_eviction_while_open() {
    use au_audio::bytes::{CacheSlot, CacheWindow, SongCache};
    use au_contracts::ids::VersionId;
    use std::io::{Read, Seek, SeekFrom};

    let cache = Arc::new(SongCache::default());
    let file = wave(3);
    let version = VersionId(1);
    cache.configure(true, file.len() as u64);
    cache.follow(CacheWindow {
        current: CacheSlot {
            version,
            token: TOKEN,
            original: true,
        },
        next: None,
        resolving: false,
    });
    let p = Player::using(file.clone(), Codec::Wav, Link::Normal, true, Some(cache.clone())).await;
    assert!(stored(&p.after(2_000).await).is_empty());
    assert_eq!(fs::read_dir(p.spill.path()).unwrap().count(), 0);
    assert_eq!(cache.bytes(), file.len() as u64);
    let Some(StreamSource::Blob { key }) = cache.source(version) else {
        panic!("missing RAM copy")
    };
    let mut replay = cache.open(&key).unwrap().bytes;
    cache.configure(false, u64::MAX);
    assert_eq!(cache.bytes(), 0);
    assert!(cache.source(version).is_none());
    replay.seek(SeekFrom::Start(65_535)).unwrap();
    let mut tail = Vec::new();
    replay.read_to_end(&mut tail).unwrap();
    assert_eq!(tail, &file[65_535..]);
}

#[tokio::test]
async fn sustained_slow_stream_waits_for_the_whole_song_and_resumes() {
    let file = wave(9);
    let p = Player::new(file.clone(), Codec::Wav, Link::Slow).await;
    let early = p.after(7_000).await;
    assert!(
        early.iter().any(|event| matches!(
            event,
            AudioEvent::DownloadProgress {
                token: TOKEN,
                percent: Some(1..=99)
            }
        )),
        "{early:?}"
    );
    let later = p.after(14_000).await;
    assert!(later.contains(&AudioEvent::DownloadProgress {
        token: TOKEN,
        percent: None
    }));
    assert_eq!(fs::read(&stored(&later)[0].1).unwrap(), file);
    assert!(later.contains(&AudioEvent::Waiting {
        token: TOKEN,
        on: false
    }));
    assert!(!later.iter().any(|event| matches!(event, AudioEvent::Failed { .. })));
}

#[tokio::test]
async fn slow_memory_stream_keeps_complete_bytes_without_a_disk_copy() {
    use au_audio::bytes::{CacheSlot, CacheWindow, SongCache};
    use au_contracts::ids::VersionId;
    use std::io::Read;

    // Keep downloading across the ordinary 60-second idle deadline.
    let file = wave(35);
    let cache = Arc::new(SongCache::default());
    cache.configure(true, file.len() as u64);
    let version = VersionId(1);
    cache.follow(CacheWindow {
        current: CacheSlot {
            token: TOKEN,
            version,
            original: true,
        },
        next: None,
        resolving: false,
    });
    let p = Player::using(file.clone(), Codec::Wav, Link::Slow, false, Some(cache.clone())).await;
    let early = p.after(7_000).await;
    assert!(
        early
            .iter()
            .any(|event| matches!(event, AudioEvent::DownloadProgress { percent: Some(_), .. }))
    );
    assert!(cache.source(version).is_none());
    let later = p.after(68_000).await;
    assert!(later.contains(&AudioEvent::DownloadProgress {
        token: TOKEN,
        percent: None
    }));
    assert!(stored(&later).is_empty());
    assert_eq!(fs::read_dir(p.spill.path()).unwrap().count(), 0);
    let Some(StreamSource::Blob { key }) = cache.source(version) else {
        panic!("missing RAM copy")
    };
    let mut replay = Vec::new();
    cache.open(&key).unwrap().bytes.read_to_end(&mut replay).unwrap();
    assert_eq!(replay, file);
}

#[tokio::test]
async fn finished_file_is_offered() {
    let file = wave(3);
    let p = Player::new(file.clone(), Codec::Wav, Link::Normal).await;
    let events = p.after(2_000).await;
    let paths: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            AudioEvent::Stored { path, .. } => Some(path),
            _ => None,
        })
        .collect();
    assert_eq!(paths.len(), 1, "{events:?}");
    assert_eq!(fs::read(paths[0]).expect("stored"), file);
    p.audio.stop();
    p.after(0).await;
    assert_eq!(fs::read_dir(p.spill.path()).expect("spill").count(), 0);
}

fn stored(events: &[AudioEvent]) -> Vec<(PlayToken, String)> {
    let name = |event: &AudioEvent| match event {
        AudioEvent::Stored { token, path } => Some((*token, path.clone())),
        _ => None,
    };
    events.iter().filter_map(name).collect()
}

#[tokio::test]
async fn whole_songs_arrive_early_where_data_is_free() {
    // 19 s for 50 s of music, and the song after it.
    let file = wave(50);
    let p = Player::with(file.clone(), Codec::Wav, Link::Normal, true).await;
    let mut next = p.item.clone();
    next.token = PlayToken(2);
    p.audio.preload_next(Some(next));
    let events = p.after(30_000).await;
    let mut done = stored(&events);
    done.sort_by_key(|(token, _)| token.0);
    assert_eq!(
        done.iter().map(|(token, _)| token.0).collect::<Vec<_>>(),
        [1, 2],
        "{events:?}"
    );
    for (_, path) in done {
        assert_eq!(fs::read(path).expect("stored"), file);
    }
    assert_eq!(p.server.requests().len(), 2, "one request for each");

    let saving = Player::new(file, Codec::Wav, Link::Normal).await;
    let events = saving.after(19_000).await;
    assert!(stored(&events).is_empty(), "only half a minute ahead");
}

#[tokio::test]
async fn what_a_jump_left_out_follows() {
    let file = wave(50);
    let p = Player::with(file.clone(), Codec::Wav, Link::Normal, true).await;
    p.after(1_000).await;
    p.audio.seek(TOKEN, 30_000, 1);
    let events = p.after(4_000).await;
    assert!(stored(&events).is_empty());
    let events = p.after(15_500).await;
    let done = stored(&events);
    assert_eq!(done.len(), 1, "{events:?}");
    assert_eq!(fs::read(&done[0].1).expect("stored"), file);
}

#[tokio::test]
async fn html_response_is_rejected_before_caching() {
    let player = Player::new(b"<html></html>".to_vec(), Codec::Wav, Link::Html).await;
    let events = player.after(1_000).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, AudioEvent::Failed { error, .. } if error.code == ErrorCode::Corrupt))
    );
    assert!(stored(&events).is_empty());
}

#[tokio::test]
async fn expired_address_fails_clearly() {
    let p = Player::playing(Link::Expire).await;
    p.audio.seek(TOKEN, 45_000, 1);
    let events = p.after(150).await;
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::Position { seq: 1, ms: 45_000, .. }))
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e, AudioEvent::Failed { token: TOKEN, error }
        if error.code == ErrorCode::PermissionDenied && !error.message.contains("hidden")
            && !error.message.contains("127.0.0.1"))),
        "{events:?}"
    );
    assert_eq!(p.server.requests().len(), 2);
}

#[tokio::test]
async fn a_new_etag_cannot_fill_an_old_gap() {
    let p = Player::playing(Link::Replace).await;
    p.audio.seek(TOKEN, 45_000, 1);
    let events = p.after(200).await;
    assert!(
        events.iter().any(|e| matches!(e, AudioEvent::Failed { error, .. }
        if error.code == ErrorCode::Conflict)),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_changed_length_is_not_a_continuation() {
    let p = Player::playing(Link::Resize).await;
    p.audio.seek(TOKEN, 45_000, 1);
    let events = p.after(200).await;
    assert!(
        events.iter().any(|e| matches!(e, AudioEvent::Failed { error, .. }
        if error.code == ErrorCode::Conflict)),
        "{events:?}"
    );
}

#[tokio::test]
async fn long_pause_releases_the_body_and_play_reopens_it() {
    let p = Player::playing(Link::Normal).await;
    p.audio.pause();
    p.after(65_000).await;
    let path = fs::read_dir(p.spill.path())
        .expect("spill")
        .next()
        .expect("partial")
        .expect("entry")
        .path();
    let size = fs::metadata(path).expect("partial size").len();
    assert!((30 * 96_000..34 * 96_000).contains(&size));
    assert_eq!(p.server.requests().len(), 1);
    p.audio.play();
    let events = p.after(2_000).await;
    assert!(events.contains(&AudioEvent::Started { token: TOKEN }));
    let requests = p.server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].header("Range").expect("resume"), format!("bytes={size}-"));
    p.audio.stop();
    p.after(0).await;
    assert_eq!(fs::read_dir(p.spill.path()).expect("spill").count(), 0);
}

#[tokio::test]
async fn gapless_through_streamed_sources() {
    let p = Player::new(wave(3), Codec::Wav, Link::Normal).await;
    let mut next = p.item.clone();
    next.token = PlayToken(2);
    next.track = TrackId(2);
    p.audio.preload_next(Some(next));
    let events = p.after(6_700).await;
    assert!(events.contains(&AudioEvent::Advanced {
        from: TOKEN,
        to: PlayToken(2),
        heard_ms: 3_000
    }));
    assert!(events.contains(&AudioEvent::Ended {
        token: PlayToken(2),
        heard_ms: 3_000
    }));
    let pcm = p.device.recorded();
    for (i, &s) in pcm[..288_000].iter().enumerate() {
        assert!((s - sample(i % 144_000)).abs() < 1e-3, "sample {i}");
    }
    assert_eq!(p.device.underruns(), 0);
}

#[tokio::test]
async fn the_next_song_wanted_early_is_not_fetched_again() {
    let p = Player::new(wave(3), Codec::Wav, Link::Normal).await;
    let mut next = p.item.clone();
    next.token = PlayToken(2);
    next.track = TrackId(2);
    p.audio.preload_next(Some(next.clone()));
    p.after(500).await;
    let asked = p.server.requests().len();

    next.token = PlayToken(3);
    p.audio.load(next, 0, true);
    let events = p.after(3_500).await;
    assert_eq!(p.server.requests().len(), asked, "it was here already");
    for event in [
        AudioEvent::Started { token: PlayToken(3) },
        AudioEvent::Ended {
            token: PlayToken(3),
            heard_ms: 3_000,
        },
    ] {
        assert!(events.contains(&event), "{events:?}");
    }
    assert_eq!(p.device.underruns(), 0);
}

/// A minute long, so that it is opened before all of it is here. Too big to keep as a file.
fn long_mp3() -> Vec<u8> {
    let made = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:duration=60:sample_rate=48000",
        ])
        .args(["-c:a", "libmp3lame", "-b:a", "192k", "-f", "mp3", "pipe:1"])
        .output()
        .expect("ffmpeg");
    assert!(made.stdout.len() > 1_000_000);
    made.stdout
}

fn failed(events: &[AudioEvent]) -> bool {
    events.iter().any(|event| matches!(event, AudioEvent::Failed { .. }))
}

#[tokio::test]
async fn a_finite_stream_can_have_an_end_time_before_the_file_is_complete() {
    let song = long_mp3();
    for (link, expected) in [(Link::Timed, 60_024), (Link::Normal, 0)] {
        let p = Player::new(song.clone(), Codec::Mp3, link).await;
        let events = p.after(2_000).await;
        assert!(
            events.iter().any(|event| matches!(
                event,
                AudioEvent::Loaded {
                    token: TOKEN,
                    duration_ms: 0,
                    ..
                }
            )),
            "a partial MP3 cannot report a definitive length: {events:?}"
        );
        let hint = events.iter().find_map(|event| match event {
            AudioEvent::DurationHint {
                token: TOKEN,
                duration_ms,
            } => Some(*duration_ms),
            _ => None,
        });
        assert_eq!(hint.unwrap_or(0), expected, "{events:?}");
        assert!(stored(&events).is_empty());
    }
}

#[tokio::test]
async fn an_mp3_that_came_ahead_can_be_taken_early() {
    let song = long_mp3();
    for wait in [150, 1_000, 3_000, 15_000] {
        let p = Player::new(song.clone(), Codec::Mp3, Link::Normal).await;
        let mut next = p.item.clone();
        next.token = PlayToken(2);
        p.audio.preload_next(Some(next.clone()));
        p.after(wait).await;
        next.token = PlayToken(3);
        p.audio.load(next, 0, true);
        let events = p.after(3_000).await;
        assert!(!failed(&events), "after {wait} ms: {events:?}");
        assert!(
            events.contains(&AudioEvent::Started { token: PlayToken(3) }),
            "{events:?}"
        );
        let out = p.device.recorded();
        assert!(out[out.len() - 48_000..].iter().any(|s| s.abs() > 0.05));
    }
}

#[tokio::test]
async fn an_mp3_can_be_searched_while_it_arrives() {
    let p = Player::new(long_mp3(), Codec::Mp3, Link::Normal).await;
    p.after(700).await;
    for (seq, to) in [(1, 40_000), (2, 5_000), (3, 50_000)] {
        p.audio.seek(TOKEN, to, seq);
        let events = p.after(8_000).await;
        assert!(!failed(&events), "to {to}: {events:?}");
        let place = events.iter().rev().find_map(|event| match event {
            AudioEvent::Position { seq: of, ms, .. } if *of == seq => Some(*ms),
            _ => None,
        });
        // The first jump waits until everything is here.
        assert!(place.is_some_and(|ms| ms > to + 500), "to {to}: {place:?}");
    }
}
