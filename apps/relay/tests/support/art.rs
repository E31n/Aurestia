//! Inject only the DNS result. The HTTP client must actually connect to the supplied socket.
use std::{future, net::SocketAddr};

use axum::{Router, body::Bytes, http::HeaderMap, response::Redirect, routing::get};
use futures_util::stream;
use image::{ImageFormat, RgbaImage};
use tokio::net::TcpListener;

use super::*;

fn art() -> Art {
    au_net::http::install_crypto_provider();
    let config = Config::parse(
        ["--web-dir", ".", "--art-host", "images.test"]
            .into_iter()
            .map(String::from),
        |_| None,
    )
    .unwrap();
    Art::new(&config)
}

async fn fixture() -> SocketAddr {
    let app = Router::new()
        .route(
            "/image",
            get(|headers: HeaderMap| async move {
                assert_eq!(headers["user-agent"], concat!("Aurestia/", env!("CARGO_PKG_VERSION")));
                assert_eq!(headers["host"], "images.test");
                let mut data = Cursor::new(Vec::new());
                RgbaImage::new(1, 1).write_to(&mut data, ImageFormat::Png).unwrap();
                data.into_inner()
            }),
        )
        .route(
            "/redirect",
            get(|| async { Redirect::temporary("http://other.test/image") }),
        )
        .route(
            "/different-host",
            get(|| async { Redirect::temporary("http://static.zerochan.net/image") }),
        )
        .route("/next", get(|| async { Redirect::temporary("/image") }))
        .route(
            "/fake",
            get(|| async { ([("content-type", "image/png")], "<html>no</html>") }),
        )
        .route(
            "/big",
            get(|| async {
                let chunk = Bytes::from(vec![0; 1024 * 1024]);
                Body::from_stream(stream::iter(
                    (0..33).map(move |_| Ok::<_, std::io::Error>(chunk.clone())),
                ))
            }),
        );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn art_only_from_allowed_hosts() {
    let peer = fixture().await;
    let service = art();
    for host in [
        "www.zerochan.net",
        "static.zerochan.net",
        "s1.zerochan.net",
        "s3.zerochan.net",
    ] {
        assert!(service.allowed(&Url::parse(&format!("https://{host}/pic")).unwrap()));
    }
    assert!(service.allowed(&Url::parse("https://cdn.jsdelivr.net/gh/arkpedia/repo/pic.png").unwrap()));
    for link in [
        "https://arknights.wiki.gg/pic",
        "https://other.test/image",
        "https://images.test.evil.test/",
        "file:///image",
        "https://user@images.test/",
        "https://images.test:8000/",
        "https://cdn.jsdelivr.net/gh/arkpedia2/pic",
        "https://cdn.jsdelivr.net/gh/arkpedia/%252e%252e/name",
        "https://cdn.jsdelivr.net/gh/arkpedia/..%2fother/pic",
    ] {
        assert!(!service.allowed(&Url::parse(link).unwrap()), "{link}");
    }
    let result = service
        .fetch(
            Url::parse("http://images.test/redirect").unwrap(),
            async |host: &str, _| {
                assert_eq!(host, "images.test");
                Ok(peer)
            },
        )
        .await;
    assert_eq!(result.unwrap_err(), 403);
    let result = art()
        .fetch(
            Url::parse("http://images.test/different-host").unwrap(),
            async |host: &str, _| {
                assert_eq!(host, "images.test");
                Ok(peer)
            },
        )
        .await;
    assert_eq!(result.unwrap_err(), 403);
}

#[tokio::test]
async fn no_way_into_the_home_network() {
    let public = "93.184.216.34:80".parse().unwrap();
    assert_eq!(checked_address([public]).unwrap(), public);
    for ip in [
        "0.0.0.0",
        "127.0.0.1",
        "10.2.3.4",
        "172.16.1.1",
        "192.168.1.1",
        "169.254.1.1",
        "100.64.1.1",
        "224.0.0.1",
        "198.18.0.1",
        "192.0.2.1",
        "::",
        "::1",
        "::ffff:127.0.0.1",
        "::ffff:93.184.216.34",
        "64:ff9b::1",
        "fe80::1",
        "fc00::1",
        "ff02::1",
        "2002:a00:1::",
        "2001:db8::1",
    ] {
        let denied = SocketAddr::new(ip.parse().unwrap(), 80);
        assert_eq!(checked_address([public, denied]).unwrap_err(), 403, "{ip}");
    }
    let peer = fixture().await;
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let result = art()
        .fetch(
            Url::parse("http://images.test/next").unwrap(),
            async |host: &str, port| {
                assert_eq!((host, port), ("images.test", 80));
                calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Ok(peer)
            },
        )
        .await
        .unwrap();
    assert_eq!(calls.into_inner(), 2);
    assert_eq!(result.headers()["content-type"], "image/png");

    let first = std::sync::atomic::AtomicBool::new(true);
    let result = art()
        .fetch(Url::parse("http://images.test/next").unwrap(), async |_, _| {
            if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                Ok(peer)
            } else {
                checked_address([peer])
            }
        })
        .await;
    assert_eq!(result.unwrap_err(), 403);
}

#[tokio::test]
async fn limits_include_streamed_bytes_and_image_signatures() {
    let peer = fixture().await;
    for (path, status) in [("big", 413), ("fake", 415)] {
        let url = Url::parse(&format!("http://images.test/{path}")).unwrap();
        assert_eq!(art().fetch(url, async |_, _| Ok(peer)).await.unwrap_err(), status);
    }
}

#[tokio::test(start_paused = true)]
async fn limits_include_dns_in_the_fifteen_seconds() {
    let start = tokio::time::Instant::now();
    let result = art()
        .fetch(Url::parse("http://images.test/image").unwrap(), async |_, _| {
            future::pending().await
        })
        .await;
    assert_eq!(result.unwrap_err(), 504);
    assert_eq!(start.elapsed(), Duration::from_secs(15));
}

#[tokio::test(start_paused = true)]
async fn client_windows_are_independent_and_expire() {
    let service = art();
    let one = IpAddr::from([192, 0, 2, 1]);
    for _ in 0..60 {
        service.admit(one).unwrap();
    }
    service.admit(IpAddr::from([192, 0, 2, 2])).unwrap();
    tokio::time::advance(Duration::from_secs(59)).await;
    assert_eq!(service.admit(one).unwrap_err(), 429);
    tokio::time::advance(Duration::from_secs(1)).await;
    service.admit(one).unwrap();
}
