//! All site names go through Net's checks before the test transport maps them to the loopback fixture.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::home::{ArtProblem, ArtRef, ArtState, SoundRef};
use au_contracts::platform::{Files, Network, Service};
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_net::art::{ArtConfig, ArtLoader};
use au_net::http::{BodyStream, Headers, Net, NetConfig, Transport, TransportRequest, install_crypto_provider};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::media::MediaRepo;
use au_testkit::{FakeFiles, FixtureServer, Route, audio_files};
use futures_util::StreamExt;
use image::{Frame, ImageFormat, Rgba, RgbaImage};
use tokio::sync::watch;

#[derive(Default)]
struct Clock(AtomicU64);

impl Runtime for Clock {
    fn spawn(&self, _: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let handle = tokio::spawn(task);
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        if ms > 1000 {
            // I/O timeout. Only advance virtual time for the per-host limiter.
            return Box::pin(std::future::pending());
        }
        self.0.fetch_add(ms, Ordering::Relaxed);
        Box::pin(std::future::ready(()))
    }

    fn unix_ms(&self) -> i64 {
        self.mono_ms() as i64
    }

    fn mono_ms(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

struct Local {
    server: FixtureServer,
    client: reqwest::Client,
    clock: Arc<Clock>,
    starts: Mutex<Vec<u64>>,
}

impl Transport for Local {
    fn execute(&self, req: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        Box::pin(async move {
            assert_eq!(req.service, Service::Art);
            assert!(req.public_only);
            assert!(!format!("{req:?}").contains("private-path"));
            self.starts.lock().unwrap().push(self.clock.mono_ms());
            if req.url.host_str() == Some("cors.test") {
                return Err(CoreError::new(ErrorCode::BlockedByBrowser, "blocked"));
            }
            let target = format!("{}{}", self.server.url(), &req.url[url::Position::BeforePath..]);
            let mut get = self.client.get(target);
            for (key, value) in req.headers.iter() {
                get = get.header(key, value);
            }
            let res = get.send().await.unwrap();
            let mut headers = Headers::new();
            for (key, value) in res.headers() {
                headers.insert(key.as_str(), value.to_str().unwrap());
            }
            // Exercise streaming enforcement separately from the declared length check on big pictures.
            if req.url.path() == "/oversized-sound" {
                headers.remove("content-length");
            }
            let status = res.status().as_u16();
            let body = res.bytes_stream().map(|part| Ok(part.unwrap().to_vec()));
            Ok(BodyStream::from_stream(status, req.url, headers, body))
        })
    }
}

struct Site {
    local: Arc<Local>,
    files: Arc<FakeFiles>,
    repo: MediaRepo,
    net: Arc<Net>,
    network: watch::Sender<Network>,
}

impl Site {
    async fn new(routes: Vec<Route>) -> Self {
        install_crypto_provider();
        let clock = Arc::new(Clock::default());
        let local = Arc::new(Local {
            server: FixtureServer::start(routes).await,
            client: reqwest::Client::builder()
                .no_proxy()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            clock: clock.clone(),
            starts: Mutex::default(),
        });
        let db = Db::open(
            DbConfig {
                location: DbLocation::Memory,
                readers: 1,
            },
            clock.clone(),
        )
        .await
        .unwrap();
        let net = Net::new(
            NetConfig {
                transport: Some(local.clone()),
                ..NetConfig::default()
            },
            clock,
        );
        Self {
            local,
            files: FakeFiles::new(),
            repo: MediaRepo::new(db),
            net,
            network: watch::channel(Network::Unmetered).0,
        }
    }

    fn loader(&self, config: ArtConfig) -> ArtLoader {
        ArtLoader::new(
            self.net.clone(),
            self.files.clone(),
            self.repo.clone(),
            self.local.clock.clone(),
            self.network.subscribe(),
            "/data/art".into(),
            config,
        )
    }
}

fn load(loader: &ArtLoader, url: &str) -> watch::Receiver<ArtState> {
    loader.load(
        &ArtRef::Link {
            url: url.into(),
            fallback: "dawn".into(),
        },
        8,
    )
}

async fn next(rx: &mut watch::Receiver<ArtState>) -> ArtState {
    rx.changed().await.unwrap();
    rx.borrow_and_update().clone()
}

fn picture(width: u32, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    RgbaImage::from_pixel(width, 2, Rgba([5, 20, 80, 122]))
        .write_to(&mut out, format)
        .unwrap();
    out.into_inner()
}

fn png() -> Vec<u8> {
    picture(32, ImageFormat::Png)
}

#[tokio::test]
async fn resolves_all_four_kinds() {
    let info = r#"{"query":{"pages":{"3":{"imageinfo":[{"url":"https://cdn.test/photo"}]}}}}"#;
    let site = Site::new(vec![
        Route::new("/photo", png()).kind("text/plain"),
        Route::new("/api.php", info),
        Route::new("/w/api.php", info),
        Route::new(
            "/custom/wiki/File:Lake",
            r#"<link href="/w/api.php?action=rsd" rel="EditURI">"#,
        ),
        Route::new("/42", r#"{"full":"https://cdn.test/photo"}"#),
        Route::new(
            "/article",
            r#"<script>"<meta property='og:image' content='/fake'>"</script>
            <META content='../photo?a=1&amp;b=2' property='og:image'>"#,
        ),
    ])
    .await;
    let loader = site.loader(ArtConfig::default());
    for url in [
        "https://cdn.test/photo",
        "https://wiki.test/wiki/File:Blue%20Lake.png",
        "https://wiki.test/index.php?title=File%3ABlue+Lake.png",
        "https://wiki.test/custom/wiki/File:Lake",
        "https://zerochan.net/42",
        "https://cdn.test/article",
    ] {
        let preview = loader.preview(url).await.unwrap();
        assert_eq!(preview.link, url);
        assert_eq!(
            preview.page.as_deref(),
            (url != "https://cdn.test/photo").then_some(url)
        );
        assert!(preview.has_alpha);
        assert_eq!((preview.width, preview.height), (32, 2));
        assert!(!format!("{preview:?}").contains("cdn.test"));
    }
    let seen = site.local.server.requests();
    assert_eq!(
        seen.iter()
            .filter(|r| r.target.contains("titles=File%3ABlue+Lake.png"))
            .count(),
        2
    );
    assert!(seen.iter().any(|r| r.target.starts_with("/w/api.php?action=query")));
    assert!(seen.iter().any(|r| r.target == "/42?json"));
    assert!(seen.iter().any(|r| r.target == "/photo?a=1&b=2"));
}

#[tokio::test]
async fn offline_uses_cache() {
    let site = Site::new(vec![Route::new("/photo", png())]).await;
    let url = "https://cdn.test/photo";
    let first = next(&mut load(&site.loader(ArtConfig::default()), url)).await;
    assert!(matches!(
        first,
        ArtState::Ready {
            width: 16,
            height: 1,
            moving: false,
            ..
        }
    ));
    site.network.send_replace(Network::Offline);
    assert_eq!(next(&mut load(&site.loader(ArtConfig::default()), url)).await, first);
    assert_eq!(site.local.server.requests().len(), 1);
}

#[tokio::test]
async fn offline_without_cache_uses_fallback() {
    let site = Site::new(vec![Route::new("/photo", png())]).await;
    site.network.send_replace(Network::Offline);
    let mut rx = load(&site.loader(ArtConfig::default()), "https://cdn.test/photo");
    assert_eq!(
        next(&mut rx).await,
        ArtState::Fallback {
            id: "dawn".into(),
            reason: ArtProblem::Offline
        }
    );
    assert!(site.local.server.requests().is_empty());
    site.network.send_replace(Network::Metered);
    assert!(matches!(next(&mut rx).await, ArtState::Ready { .. }));
}

#[tokio::test]
async fn bad_links_fall_back() {
    let site = Site::new(vec![
        Route::new("/login", "<html><form><input type=password></form></html>"),
        Route::new("/svg", "<svg><script/></svg>").kind("image/png"),
        Route::new("/big", vec![0; 40_000_000]),
        Route::new("/wide", picture(12000, ImageFormat::Png)),
        Route::new("/again", "").status(302).header("Location", "/again"),
        Route::new("/home", "")
            .status(302)
            .header("Location", "https://127.0.0.1/private"),
        Route::new("/credentials", "")
            .status(302)
            .header("Location", "https://guest@cdn.test/private"),
        Route::new("/script", "<meta property='og:image' content='javascript:alert(1)'>"),
    ])
    .await;
    let loader = site.loader(ArtConfig::default());
    for (path, reason) in [
        ("private-path", ArtProblem::NotFound),
        ("login", ArtProblem::Blocked),
        ("svg", ArtProblem::NotAnImage),
        ("big", ArtProblem::TooLarge),
        ("wide", ArtProblem::TooLarge),
        ("again", ArtProblem::Blocked),
        ("home", ArtProblem::Blocked),
        ("credentials", ArtProblem::Blocked),
        ("script", ArtProblem::Blocked),
    ] {
        let mut rx = load(&loader, &format!("https://cdn.test/{path}"));
        assert_eq!(
            next(&mut rx).await,
            ArtState::Fallback {
                id: "dawn".into(),
                reason
            }
        );
    }
    assert!(!site.local.server.requests().iter().any(|r| r.target == "/private"));
}

#[tokio::test]
async fn last_good_copy_survives_a_404() {
    let site = Site::new(vec![Route::new("/photo", png()).header("ETag", "\"v1\"")]).await;
    let url = "https://cdn.test/photo";
    let loader = site.loader(ArtConfig::default());
    let before = loader.preview(url).await.unwrap();
    let then = site.repo.art(url).await.unwrap().unwrap().fetched_at;
    let bytes = site.files.read(&before.path).await.unwrap();
    for status in [404, 304] {
        let mut later = Site::new(vec![Route::new("/photo", "").status(status)]).await;
        later.files = site.files.clone();
        later.repo = site.repo.clone();
        later.local.clock.0.store(31 * 86_400_000, Ordering::Relaxed);
        let mut rx = later.loader(ArtConfig::default()).load(
            &ArtRef::Link {
                url: url.into(),
                fallback: "dawn".into(),
            },
            16,
        );
        let ArtState::Ready { path, .. } = next(&mut rx).await else {
            panic!("lost cached picture")
        };
        assert_eq!(path, before.path);
        assert!(rx.changed().await.is_err());
        let seen = later.local.server.requests();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].target, "/photo");
        assert_eq!(seen[0].header("if-none-match"), Some("\"v1\""));
        assert_eq!(site.files.read(&before.path).await.unwrap(), bytes);
        let saved = site.repo.art(url).await.unwrap().unwrap();
        assert_eq!(saved.path, before.path);
        assert_eq!(saved.fetched_at > then, status == 304);
    }
}

fn gif(frames: usize, width: u32) -> Vec<u8> {
    let mut bytes = Vec::new();
    image::codecs::gif::GifEncoder::new(&mut bytes)
        .encode_frames((0..frames).map(|_| Frame::new(RgbaImage::new(width, 2))))
        .unwrap();
    bytes
}

fn chunk(out: &mut Vec<u8>, name: &[u8; 4], data: &[u8]) {
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(name);
    out.extend(data);
    let mut crc = u32::MAX;
    for byte in name.iter().chain(data) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xedb88320
            } else {
                crc >> 1
            };
        }
    }
    out.extend((!crc).to_be_bytes());
}

fn apng() -> Vec<u8> {
    let still = png();
    let mut out = still[..33].to_vec();
    let mut payload = Vec::new();
    let mut rest = &still[33..];
    while !rest.is_empty() {
        let n = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        if &rest[4..8] == b"IDAT" {
            payload.extend_from_slice(&rest[8..8 + n]);
        }
        rest = &rest[12 + n..];
    }
    chunk(&mut out, b"acTL", &[0, 0, 0, 2, 0, 0, 0, 0]);
    let mut control = [0; 26];
    control[4..12].copy_from_slice(&still[16..24]);
    control[21] = 10;
    chunk(&mut out, b"fcTL", &control);
    chunk(&mut out, b"IDAT", &payload);
    control[3] = 1;
    chunk(&mut out, b"fcTL", &control);
    let mut second = 2_u32.to_be_bytes().to_vec();
    second.extend(payload);
    chunk(&mut out, b"fdAT", &second);
    chunk(&mut out, b"IEND", &[]);
    out
}

fn webp() -> Vec<u8> {
    let still = picture(2, ImageFormat::WebP);
    let mut out = b"RIFF\0\0\0\0WEBPVP8X".to_vec();
    out.extend(10_u32.to_le_bytes());
    out.extend([0x12, 0, 0, 0, 1, 0, 0, 1, 0, 0]);
    out.extend(b"ANIM");
    out.extend(6_u32.to_le_bytes());
    out.extend([0; 6]);
    for _ in 0..2 {
        out.extend(b"ANMF");
        out.extend((still.len() as u32 + 4).to_le_bytes());
        out.extend([0, 0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 100, 0, 0, 0]);
        out.extend(&still[12..]);
    }
    let size = (out.len() as u32 - 8).to_le_bytes();
    out[4..8].copy_from_slice(&size);
    out
}

#[tokio::test]
async fn moving_pictures_stay_whole() {
    let pictures = [gif(2, 2), webp(), apng()];
    let routes = pictures
        .iter()
        .enumerate()
        .map(|(i, data)| Route::new(&format!("/{i}"), data.clone()));
    let site = Site::new(routes.collect()).await;
    let loader = site.loader(ArtConfig::default());
    for (i, bytes) in pictures.into_iter().enumerate() {
        let url = format!("https://cdn.test/{i}");
        let ArtState::Ready { path, moving: true, .. } = next(&mut load(&loader, &url)).await else {
            panic!("expected a moving picture for format {i}");
        };
        assert_eq!(site.files.read(&path).await.unwrap(), bytes);
        site.files.write("/data/picked", bytes.clone()).await.unwrap();
        let mut rx = loader.load(
            &ArtRef::File {
                path: "/data/picked".into(),
            },
            1,
        );
        let ArtState::Ready { path, moving: true, .. } = next(&mut rx).await else {
            panic!("bad import")
        };
        assert_ne!(path, "/data/picked");
        assert_eq!(site.files.read(&path).await.unwrap(), bytes);
    }
    for bytes in [gif(601, 1), gif(2, 2100)] {
        site.files.write("/data/picked", bytes).await.unwrap();
        let mut rx = loader.load(
            &ArtRef::File {
                path: "/data/picked".into(),
            },
            8,
        );
        assert!(matches!(
            next(&mut rx).await,
            ArtState::Fallback {
                reason: ArtProblem::TooLarge,
                ..
            }
        ));
    }
}

#[tokio::test]
async fn sounds_are_fetched_alike() {
    let tone = |ext: &str| std::fs::read(audio_files::fixture(&format!("sine-1.{ext}"))).unwrap();
    let sounds = [
        (audio_files::wav(&[0.0; 8000], 8000, 1), None),
        (tone("ogg"), None),
        (tone("opus"), None),
        (tone("mp3"), None),
        (png(), Some(ArtProblem::NotAnImage)),
        (audio_files::wav(&vec![0.0; 88000], 8000, 1), Some(ArtProblem::TooLarge)),
        (vec![0; 2_200_000], Some(ArtProblem::TooLarge)),
    ];
    let path = |i: usize| {
        if i == 6 {
            "/oversized-sound".to_owned()
        } else {
            format!("/{i}")
        }
    };
    let routes = sounds
        .iter()
        .enumerate()
        .map(|(i, (data, _))| Route::new(&path(i), data.clone()));
    let site = Site::new(routes.collect()).await;
    let loader = site.loader(ArtConfig::default());
    for (i, (bytes, problem)) in sounds.into_iter().enumerate() {
        site.files.write("/data/picked", bytes.clone()).await.unwrap();
        for source in [
            SoundRef::Link {
                url: format!("https://cdn.test{}", path(i)),
            },
            SoundRef::File {
                path: "/data/picked".into(),
            },
        ] {
            let result = loader.sound(&source).await;
            if let Some(reason) = problem {
                assert_eq!(result, Err(reason));
            } else {
                let path = result.unwrap();
                assert_ne!(path, "/data/picked");
                assert_eq!(site.files.read(&path).await.unwrap(), bytes);
            }
        }
    }
}

#[tokio::test]
async fn honest_user_agent() {
    let site = Site::new(vec![
        Route::new("/1", "")
            .status(302)
            .header("location", "https://else.test/api"),
        Route::new("/api", r#"{"full":"https://cdn.test/photo"}"#),
        Route::new("/photo", png()),
    ])
    .await;
    let app = concat!("Aurestia/", env!("CARGO_PKG_VERSION"));
    for (name, expected) in [
        ("", app.into()),
        ("sky_42", format!("{app} - sky_42")),
        ("mail@test", app.into()),
    ] {
        let loader = site.loader(ArtConfig {
            zerochan_user: name.into(),
            ..ArtConfig::default()
        });
        loader
            .preview(&format!("https://zerochan.net/1?case={}", name.len()))
            .await
            .unwrap();
        let seen = site.local.server.requests();
        assert_eq!(seen[seen.len() - 3].header("user-agent"), Some(expected.as_str()));
        for r in &seen[seen.len() - 2..] {
            assert_eq!(r.header("user-agent"), Some(app));
        }
    }
}

#[tokio::test]
async fn polite() {
    let site = Site::new(vec![]).await;
    let loader = site.loader(ArtConfig::default());
    for i in 1..=61 {
        assert_eq!(
            loader.preview(&format!("https://zerochan.net/{i}")).await,
            Err(ArtProblem::NotFound)
        );
    }
    let times = site.local.starts.lock().unwrap();
    assert_eq!(times.len(), 61);
    assert!(times.windows(2).all(|pair| pair[1] - pair[0] >= 1000));
    assert!(times[60] - times[0] >= 60_000);
}

#[tokio::test]
async fn pinned_art_is_not_evicted() {
    let site = Site::new(vec![
        Route::new("/keep", png()),
        Route::new("/old", png()),
        Route::new("/new", png()),
    ])
    .await;
    let loader = site.loader(ArtConfig {
        cache_bytes: 2 * png().len() as u64,
        ..ArtConfig::default()
    });
    let keep = "https://cdn.test/keep";
    loader.pin(&[keep.into()]);
    let pinned = loader.preview(keep).await.unwrap();
    let old = loader.preview("https://cdn.test/old").await.unwrap();
    let new = loader.preview("https://cdn.test/new").await.unwrap();
    assert!(site.files.read(&pinned.path).await.is_ok());
    assert!(site.files.read(&old.path).await.is_err());
    assert!(site.files.read(&new.path).await.is_ok());
}

#[tokio::test]
async fn privacy_switch_blocks_it() {
    let site = Site::new(vec![]).await;
    site.net.set_offline_only(true);
    let loader = site.loader(ArtConfig::default());
    let url = "https://cdn.test/private-path";
    assert_eq!(loader.preview(url).await, Err(ArtProblem::Blocked));
    assert_eq!(
        loader.sound(&SoundRef::Link { url: url.into() }).await,
        Err(ArtProblem::Blocked)
    );
    assert!(site.local.server.requests().is_empty());
}

#[tokio::test]
async fn browser_block_needs_a_relay() {
    let site = Site::new(vec![Route::new("/proxy/art", png())]).await;
    let link = "https://cors.test/private-path";
    assert_eq!(
        site.loader(ArtConfig::default()).preview(link).await,
        Err(ArtProblem::Blocked)
    );
    let loader = site.loader(ArtConfig {
        relay: Some("https://relay.test".parse().unwrap()),
        ..ArtConfig::default()
    });
    assert_eq!(loader.preview(link).await.unwrap().image_url, link);
    assert_eq!(
        site.local.server.requests()[0].target,
        "/proxy/art?url=https%3A%2F%2Fcors.test%2Fprivate-path"
    );
}
