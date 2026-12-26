#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, WidgetId};
use au_contracts::platform::Service;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_net::http::{
    Body, BodyStream, CertificateRules, Headers, Method, Net, NetConfig, Request, Response, Retry, Transport,
    TransportRequest, check_public_url, install_crypto_provider, is_public_ip, public_addresses, redact_url,
    retry_delay_ms, status_error,
};
use au_testkit::{FakeRuntime, FixtureServer, Route};
use futures_util::StreamExt;
use futures_util::future::{Either, join, join_all, select};
use url::Url;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn url(text: &str) -> Url {
    Url::parse(text).unwrap()
}

fn request(method: Method, text: &str, service: Service) -> Request {
    Request {
        method,
        url: url(text),
        headers: Headers::new(),
        body: Body::empty(),
        timeout_ms: 5_000,
        retry: Retry::NONE,
        service,
        max_bytes: None,
        public_only: false,
        any_status: false,
    }
}

#[derive(Clone)]
struct Seen {
    method: Method,
    url: Url,
    headers: Headers,
    body: Vec<u8>,
    at_ms: u64,
}

type Handler = dyn Fn(Seen) -> BoxFut<'static, Result<BodyStream, CoreError>> + Send + Sync;

struct Fake {
    rt: Arc<FakeRuntime>,
    seen: Arc<Mutex<Vec<Seen>>>,
    handler: Box<Handler>,
}

impl Fake {
    fn new(
        rt: Arc<FakeRuntime>,
        handler: impl Fn(Seen) -> BoxFut<'static, Result<BodyStream, CoreError>> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            rt,
            seen: Arc::new(Mutex::new(Vec::new())),
            handler: Box::new(handler),
        })
    }

    fn seen(&self) -> Vec<Seen> {
        lock(&self.seen).clone()
    }
}

impl Transport for Fake {
    fn execute(&self, request: TransportRequest) -> BoxFut<'_, Result<BodyStream, CoreError>> {
        let seen = Seen {
            method: request.method,
            url: request.url,
            headers: request.headers,
            body: request.body.as_bytes().to_vec(),
            at_ms: self.rt.mono_ms(),
        };
        lock(&self.seen).push(seen.clone());
        let fut = (self.handler)(seen);
        Box::pin(fut)
    }
}

fn net_with(fake: Arc<Fake>, rt: Arc<FakeRuntime>) -> Arc<Net> {
    let transport: Arc<dyn Transport> = fake;
    let config = NetConfig {
        certificates: Arc::new(CertificateRules::new()),
        transport: Some(transport),
    };
    Net::new(config, rt)
}

fn streams(status: u16, url: Url, headers: &[(&str, &str)], chunks: Vec<Vec<u8>>) -> BodyStream {
    let mut head = Headers::new();
    for (name, value) in headers {
        head.append(*name, *value);
    }
    let stream = futures_util::stream::iter(chunks.into_iter().map(Ok::<Vec<u8>, CoreError>));
    BodyStream::from_stream(status, url, head, stream)
}

fn reply(
    seen: &Seen,
    status: u16,
    headers: &[(&str, &str)],
    body: impl Into<Vec<u8>>,
) -> BoxFut<'static, Result<BodyStream, CoreError>> {
    let stream = streams(status, seen.url.clone(), headers, vec![body.into()]);
    Box::pin(async move { Ok::<BodyStream, CoreError>(stream) })
}

#[test]
fn retries_only_when_safe() {
    // GET retries 502, 503 and 504 with growing pauses.
    let rt = FakeRuntime::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fake = Fake::new(rt.clone(), move |seen| {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        match call {
            1 => reply(&seen, 502, &[], Vec::new()),
            2 => reply(&seen, 503, &[], Vec::new()),
            3 => reply(&seen, 504, &[], Vec::new()),
            _ => reply(&seen, 200, &[], b"ok".to_vec()),
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "http://example.test/retry", Service::Lrclib);
    req.retry = Retry {
        attempts: 3,
        idempotent: false,
    };
    let response = rt.block_on(net.send(req)).unwrap();
    assert_eq!(response.body, b"ok");
    let seen = fake.seen();
    assert_eq!(seen.len(), 4);
    let pauses: Vec<u64> = seen.windows(2).map(|pair| pair[1].at_ms - pair[0].at_ms).collect();
    assert_eq!(pauses, vec![250, 500, 1_000]);

    // GET retries a timeout, measured on the virtual clock.
    let rt = FakeRuntime::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let rt_for = rt.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call == 1 {
            let rt = rt_for.clone();
            let url = seen.url.clone();
            Box::pin(async move {
                rt.sleep_ms(500).await;
                Ok::<BodyStream, CoreError>(streams(200, url, &[], vec![b"late".to_vec()]))
            })
        } else {
            reply(&seen, 200, &[], b"fast".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "http://example.test/slow", Service::Lrclib);
    req.timeout_ms = 100;
    req.retry = Retry {
        attempts: 1,
        idempotent: false,
    };
    let response = rt.block_on(net.send(req)).unwrap();
    assert_eq!(response.body, b"fast");
    let seen = fake.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].at_ms - seen[0].at_ms, 350);

    // POST does not retry unless marked idempotent.
    let rt = FakeRuntime::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fake = Fake::new(rt.clone(), move |seen| {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call == 1 {
            reply(&seen, 502, &[], Vec::new())
        } else {
            reply(&seen, 200, &[], b"posted".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Post, "http://example.test/post", Service::Lrclib);
    req.retry = Retry {
        attempts: 2,
        idempotent: false,
    };
    req.body = Body::bytes(b"payload".to_vec());
    let error = rt.block_on(net.send(req)).unwrap_err();
    assert_eq!(error.code, ErrorCode::Offline);
    assert_eq!(fake.seen().len(), 1);

    let rt = FakeRuntime::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fake = Fake::new(rt.clone(), move |seen| {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call == 1 {
            reply(&seen, 502, &[], Vec::new())
        } else {
            reply(&seen, 200, &[], seen.body.clone())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Post, "http://example.test/post", Service::Lrclib);
    req.retry = Retry {
        attempts: 1,
        idempotent: true,
    };
    req.body = Body::bytes(b"payload".to_vec());
    let response = rt.block_on(net.send(req)).unwrap();
    assert_eq!(response.body, b"payload");
    let seen = fake.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].method, Method::Post);
    assert_eq!(seen[1].body, b"payload");
}

#[test]
fn honours_retry_after() {
    let rt = FakeRuntime::new();
    let calls = Arc::new(AtomicUsize::new(0));
    let fake = Fake::new(rt.clone(), move |seen| {
        let call = calls.fetch_add(1, Ordering::SeqCst) + 1;
        if call == 1 {
            reply(&seen, 429, &[("Retry-After", "7")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"after".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "http://example.test/rate", Service::Lrclib);
    req.retry = Retry {
        attempts: 1,
        idempotent: false,
    };
    let response = rt.block_on(net.send(req)).unwrap();
    assert_eq!(response.body, b"after");
    let seen = fake.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].at_ms - seen[0].at_ms, 7_000);
    assert_eq!(retry_delay_ms(0, Some(7_000)), 7_000);

    // The final 429 carries the delay for the caller, without a second request.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        reply(&seen, 429, &[("Retry-After", "7")], Vec::new())
    });
    let net = net_with(fake, rt.clone());
    let error = rt
        .block_on(net.send(request(Method::Get, "http://example.test/rate", Service::Lrclib)))
        .unwrap_err();
    assert_eq!(
        error.code,
        ErrorCode::RateLimited {
            retry_after_ms: Some(7_000)
        }
    );
}

#[test]
fn offline_only_blocks_outside_services() {
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| reply(&seen, 200, &[], Vec::new()));
    let net = net_with(fake.clone(), rt.clone());
    net.set_offline_only(true);
    let blocked = [
        Service::Lrclib,
        Service::ListenBrainz,
        Service::LastFm,
        Service::Art,
        Service::Translate,
        Service::Relay,
        Service::Widget(WidgetId("dev.example.clock".into())),
        Service::Assets,
    ];
    for service in blocked {
        let req = request(Method::Get, "http://example.test/", service);
        let error = rt.block_on(net.send(req)).unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
    }
    let error = rt
        .block_on(net.open(request(Method::Get, "http://example.test/", Service::Lrclib)))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(fake.seen().is_empty());

    let allowed = request(Method::Get, "http://example.test/ok", Service::Source(SourceId(1)));
    assert_eq!(rt.block_on(net.send(allowed)).unwrap().status, 200);
    assert_eq!(fake.seen().len(), 1);

    net.set_offline_only(false);
    let outside = request(Method::Get, "http://example.test/ok", Service::Lrclib);
    assert_eq!(rt.block_on(net.send(outside)).unwrap().status, 200);
    assert_eq!(fake.seen().len(), 2);
}

struct Capture {
    lines: Arc<Mutex<Vec<String>>>,
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        struct Visitor(String);
        impl tracing::field::Visit for Visitor {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                use std::fmt::Write;
                let _ = write!(self.0, "{}={:?} ", field.name(), value);
            }

            fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
                use std::fmt::Write;
                let _ = write!(self.0, "{}={} ", field.name(), value);
            }
        }
        let mut visitor = Visitor(String::new());
        event.record(&mut visitor);
        lock(&self.lines).push(visitor.0);
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn secrets_never_logged() {
    let lines = Arc::new(Mutex::new(Vec::new()));
    let rt = FakeRuntime::new();
    let rt_for = rt.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let wait = rt_for.clone();
        Box::pin(async move {
            wait.sleep_ms(500).await;
            Ok::<BodyStream, CoreError>(streams(200, seen.url, &[], vec![]))
        })
    });
    let net = net_with(fake, rt.clone());
    let mut req = request(
        Method::Get,
        "http://example.test/search?api_key=query-secret&q=1",
        Service::Lrclib,
    );
    req.timeout_ms = 50;
    req.headers.insert("authorization", "Bearer header-secret");
    req.headers.insert("x-private", "header-secret");
    req.body = Body::bytes(b"body-secret".to_vec());
    let request_debug = format!("{req:?}");
    let mut response_headers = Headers::new();
    response_headers.insert("set-cookie", "session=header-secret");
    let response = Response {
        status: 200,
        url: url("http://example.test/search?api_key=query-secret"),
        headers: response_headers,
        body: b"body-secret".to_vec(),
    };
    let response_debug = format!("{response:?}");

    let captured = lines.clone();
    let result = tracing::subscriber::with_default(Capture { lines: captured }, || {
        // Another test may have come by here first, when nobody was listening, and tracing remembers that.
        tracing::callsite::rebuild_interest_cache();
        rt.block_on(net.send(req))
    });
    let error = result.unwrap_err();
    assert_eq!(error.code, ErrorCode::Timeout);

    let redacted = redact_url(&url("http://example.test/search?token=query-secret#fragment"));
    let texts = [
        error.message.as_str(),
        request_debug.as_str(),
        response_debug.as_str(),
        redacted.as_str(),
    ];
    for text in texts {
        assert!(!text.contains("query-secret"), "{text}");
        assert!(!text.contains("header-secret"), "{text}");
        assert!(!text.contains("body-secret"), "{text}");
    }
    assert_eq!(redacted, "http://example.test/search");
    let logged = lock(&lines);
    assert!(!logged.is_empty(), "a request must leave a log line");
    for line in logged.iter() {
        assert!(!line.contains("query-secret"), "{line}");
        assert!(!line.contains("header-secret"), "{line}");
        assert!(!line.contains("body-secret"), "{line}");
    }
}

#[test]
fn public_only_refuses_the_home_network() {
    let forbidden_v4 = [
        "127.0.0.1",
        "10.0.0.1",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.1",
        "169.254.1.1",
        "0.0.0.0",
        "100.64.0.1",
        "100.127.255.254",
        "224.0.0.1",
        "255.255.255.255",
    ];
    for text in forbidden_v4 {
        let ip: IpAddr = text.parse().unwrap();
        assert!(!is_public_ip(ip), "{text}");
    }
    for text in [
        "::1",
        "::",
        "fe80::1",
        "fc00::1",
        "fd00::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:10.1.2.3",
        "::ffff:192.168.0.1",
        "::ffff:169.254.1.1",
    ] {
        let ip: IpAddr = text.parse().unwrap();
        assert!(!is_public_ip(ip), "{text}");
    }
    for text in [
        "8.8.8.8",
        "1.1.1.1",
        "93.184.216.34",
        "100.128.0.1",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "::ffff:8.8.8.8",
    ] {
        let ip: IpAddr = text.parse().unwrap();
        assert!(is_public_ip(ip), "{text}");
    }

    let loopback: SocketAddr = "127.0.0.1:80".parse().unwrap();
    assert_eq!(
        public_addresses([loopback]).unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    let mixed: Vec<SocketAddr> = vec!["8.8.8.8:443".parse().unwrap(), "10.0.0.1:443".parse().unwrap()];
    assert_eq!(public_addresses(mixed).unwrap_err().code, ErrorCode::PermissionDenied);
    let public: Vec<SocketAddr> = vec!["8.8.8.8:443".parse().unwrap(), "1.1.1.1:443".parse().unwrap()];
    assert_eq!(public_addresses(public.clone()).unwrap(), public);

    assert_eq!(
        check_public_url(&url("http://127.0.0.1/secret")).unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(
        check_public_url(&url("http://[::ffff:10.0.0.1]/")).unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert!(check_public_url(&url("http://8.8.8.8/")).is_ok());
    assert!(check_public_url(&url("https://example.test/")).is_ok());

    // Checked before the first connection, and again at every redirect.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| reply(&seen, 200, &[], b"public".to_vec()));
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "http://127.0.0.1:1234/", Service::Lrclib);
    req.public_only = true;
    assert_eq!(
        rt.block_on(net.send(req)).unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert!(fake.seen().is_empty());

    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        if seen.url.path() == "/start" {
            reply(&seen, 302, &[("Location", "http://127.0.0.1/secret")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"must not arrive".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "http://8.8.8.8/start", Service::Lrclib);
    req.public_only = true;
    assert_eq!(
        rt.block_on(net.send(req)).unwrap_err().code,
        ErrorCode::PermissionDenied
    );
    assert_eq!(fake.seen().len(), 1);

    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        if seen.url.path() == "/start" {
            reply(&seen, 302, &[("Location", "http://1.1.1.1/next")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"public".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "http://8.8.8.8/start", Service::Lrclib);
    req.public_only = true;
    let response = rt.block_on(net.send(req)).unwrap();
    assert_eq!(response.body, b"public");
    assert_eq!(fake.seen().len(), 2);
    assert_eq!(fake.seen()[1].url.host_str(), Some("1.1.1.1"));
}

struct DropFlag(Arc<AtomicUsize>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn too_large_body_stops_early() {
    let rt = FakeRuntime::new();
    let dropped = Arc::new(AtomicUsize::new(0));
    let yielded = Arc::new(AtomicUsize::new(0));
    let dropped_for = dropped.clone();
    let yielded_for = yielded.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let dropped = dropped_for.clone();
        let yielded = yielded_for.clone();
        let url = seen.url.clone();
        Box::pin(async move {
            let guard = DropFlag(dropped);
            let chunks = vec![vec![1u8; 300], vec![2u8; 300], vec![3u8; 300], vec![4u8; 300]];
            let stream = futures_util::stream::unfold((guard, chunks.into_iter()), move |(guard, mut chunks)| {
                let yielded = yielded.clone();
                async move {
                    let chunk = chunks.next()?;
                    yielded.fetch_add(1, Ordering::SeqCst);
                    Some((Ok::<Vec<u8>, CoreError>(chunk), (guard, chunks)))
                }
            });
            Ok::<BodyStream, CoreError>(BodyStream::from_stream(200, url, Headers::new(), stream))
        })
    });
    let net = net_with(fake, rt.clone());
    let mut req = request(Method::Get, "http://example.test/big", Service::Lrclib);
    req.max_bytes = Some(500);
    let error = rt.block_on(net.send(req)).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(yielded.load(Ordering::SeqCst), 2);
    assert_eq!(dropped.load(Ordering::SeqCst), 1);

    // A declared Content-Length is refused before the body is read, and the stream is dropped.
    let rt = FakeRuntime::new();
    let dropped = Arc::new(AtomicUsize::new(0));
    let dropped_for = dropped.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let dropped = dropped_for.clone();
        let url = seen.url.clone();
        Box::pin(async move {
            let guard = DropFlag(dropped);
            let stream = futures_util::stream::unfold((guard, false), |(guard, done)| async move {
                if done {
                    return None;
                }
                Some((Ok::<Vec<u8>, CoreError>(vec![7u8; 10]), (guard, true)))
            });
            let mut headers = Headers::new();
            headers.insert("content-length", "1000");
            Ok::<BodyStream, CoreError>(BodyStream::from_stream(200, url, headers, stream))
        })
    });
    let net = net_with(fake, rt.clone());
    let mut req = request(Method::Get, "http://example.test/big", Service::Lrclib);
    req.max_bytes = Some(500);
    assert_eq!(rt.block_on(net.send(req)).unwrap_err().code, ErrorCode::InvalidInput);
    assert_eq!(dropped.load(Ordering::SeqCst), 1);

    // The streaming API fails at the same limit and drops the stream too.
    let rt = FakeRuntime::new();
    let dropped = Arc::new(AtomicUsize::new(0));
    let dropped_for = dropped.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let dropped = dropped_for.clone();
        let url = seen.url.clone();
        Box::pin(async move {
            let guard = DropFlag(dropped);
            let chunks = vec![vec![1u8; 300], vec![2u8; 300], vec![3u8; 300]];
            let stream = futures_util::stream::unfold((guard, chunks.into_iter()), |(guard, mut chunks)| async move {
                let chunk = chunks.next()?;
                Some((Ok::<Vec<u8>, CoreError>(chunk), (guard, chunks)))
            });
            Ok::<BodyStream, CoreError>(BodyStream::from_stream(200, url, Headers::new(), stream))
        })
    });
    let net = net_with(fake, rt.clone());
    let mut req = request(Method::Get, "http://example.test/stream", Service::Lrclib);
    req.max_bytes = Some(500);
    rt.block_on(async {
        let mut body = net.open(req).await.unwrap();
        let first = body.next().await.unwrap().unwrap();
        assert_eq!(first.len(), 300);
        assert!(body.next().await.unwrap().is_err());
        assert!(body.next().await.is_none());
    });
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}

#[test]
fn per_host_limit() {
    let rt = FakeRuntime::new();
    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let max_for = max_active.clone();
    let rt_for = rt.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let active = active.clone();
        let max = max_for.clone();
        let rt = rt_for.clone();
        Box::pin(async move {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            max.fetch_max(now, Ordering::SeqCst);
            rt.sleep_ms(100).await;
            active.fetch_sub(1, Ordering::SeqCst);
            Ok::<BodyStream, CoreError>(streams(200, seen.url, &[], vec![Vec::new()]))
        })
    });
    let net = net_with(fake, rt.clone());
    let results = rt.block_on(async {
        join_all(
            (0..7)
                .map(|_| request(Method::Get, "http://busy.example/item", Service::Lrclib))
                .map(|req| net.send(req)),
        )
        .await
    });
    assert_eq!(results.len(), 7);
    for result in &results {
        assert!(result.is_ok());
    }
    assert_eq!(max_active.load(Ordering::SeqCst), 6);

    // Service::Art starts at most one request per second per host; another host is not delayed.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| reply(&seen, 200, &[], Vec::new()));
    let net = net_with(fake.clone(), rt.clone());
    let requests = [
        request(Method::Get, "http://art.example/one", Service::Art),
        request(Method::Get, "http://art.example/two", Service::Art),
        request(Method::Get, "http://other.example/one", Service::Art),
    ];
    let results = rt.block_on(async { join_all(requests.into_iter().map(|req| net.send(req))).await });
    for result in &results {
        assert!(result.is_ok());
    }
    let seen = fake.seen();
    let art_times: Vec<u64> = seen
        .iter()
        .filter(|entry| entry.url.host_str() == Some("art.example"))
        .map(|entry| entry.at_ms)
        .collect();
    assert_eq!(art_times, vec![0, 1_000]);
    let other = seen
        .iter()
        .find(|entry| entry.url.host_str() == Some("other.example"))
        .unwrap();
    assert_eq!(other.at_ms, 0);
}

#[test]
fn dropping_a_body_stream_releases_its_place() {
    let rt = FakeRuntime::new();
    let dropped = Arc::new(AtomicUsize::new(0));
    let dropped_for = dropped.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let dropped = dropped_for.clone();
        let url = seen.url.clone();
        Box::pin(async move {
            let guard = DropFlag(dropped);
            let chunks = vec![vec![1u8, 2, 3]].into_iter();
            let stream = futures_util::stream::unfold((guard, chunks), |(guard, mut chunks)| async move {
                let chunk = chunks.next()?;
                Some((Ok::<Vec<u8>, CoreError>(chunk), (guard, chunks)))
            });
            Ok::<BodyStream, CoreError>(BodyStream::from_stream(200, url, Headers::new(), stream))
        })
    });
    let net = net_with(fake.clone(), rt.clone());
    rt.block_on(async {
        let mut held = Vec::new();
        for _ in 0..6 {
            let req = request(Method::Get, "http://streams.example/a", Service::Lrclib);
            held.push(net.open(req).await.unwrap());
        }
        let seventh = net.open(request(Method::Get, "http://streams.example/a", Service::Lrclib));
        let release = async {
            rt.sleep_ms(10).await;
            drop(held.pop());
        };
        let (seven, _) = join(seventh, release).await;
        assert!(seven.is_ok());
        assert_eq!(fake.seen().len(), 7);
        assert_eq!(fake.seen()[6].at_ms, 10);
        assert_eq!(dropped.load(Ordering::SeqCst), 1);
    });
}

#[test]
fn dropping_a_send_future_cancels() {
    let rt = FakeRuntime::new();
    let active = Arc::new(AtomicUsize::new(0));
    let active_for = active.clone();
    let rt_for = rt.clone();
    let fake = Fake::new(rt.clone(), move |seen| {
        let active = active_for.clone();
        let rt = rt_for.clone();
        Box::pin(async move {
            struct Active(Arc<AtomicUsize>);
            impl Drop for Active {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _guard = Active(active.clone());
            active.fetch_add(1, Ordering::SeqCst);
            rt.sleep_ms(500).await;
            Ok::<BodyStream, CoreError>(streams(200, seen.url, &[], vec![]))
        })
    });
    let net = net_with(fake.clone(), rt.clone());
    rt.block_on(async {
        let send = net.send(request(Method::Get, "http://slow.example/a", Service::Lrclib));
        let pending = match select(Box::pin(send), futures_util::future::ready(())).await {
            Either::Left(_) => panic!("the request completed without time passing"),
            Either::Right(((), pending)) => pending,
        };
        assert_eq!(active.load(Ordering::SeqCst), 1);
        drop(pending);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    });
    assert_eq!(fake.seen().len(), 1);
}

#[test]
fn status_codes_map_in_one_place() {
    assert!(status_error(200, None).is_none());
    assert!(status_error(204, None).is_none());
    assert!(status_error(304, None).is_none());
    assert_eq!(status_error(400, None).unwrap().code, ErrorCode::InvalidInput);
    assert_eq!(status_error(401, None).unwrap().code, ErrorCode::Unauthorized);
    assert_eq!(status_error(403, None).unwrap().code, ErrorCode::PermissionDenied);
    assert_eq!(status_error(404, None).unwrap().code, ErrorCode::NotFound);
    assert_eq!(status_error(408, None).unwrap().code, ErrorCode::Timeout);
    assert_eq!(status_error(409, None).unwrap().code, ErrorCode::Conflict);
    assert_eq!(status_error(412, None).unwrap().code, ErrorCode::Conflict);
    let limited = status_error(429, Some(7_000)).unwrap();
    assert_eq!(
        limited.code,
        ErrorCode::RateLimited {
            retry_after_ms: Some(7_000)
        }
    );
    assert!(limited.retryable);
    assert_eq!(status_error(451, None).unwrap().code, ErrorCode::PermissionDenied);
    let internal = status_error(500, None).unwrap();
    assert_eq!(internal.code, ErrorCode::Internal);
    assert!(!internal.retryable);
    assert_eq!(status_error(501, None).unwrap().code, ErrorCode::Unsupported);
    let unavailable = status_error(503, None).unwrap();
    assert_eq!(unavailable.code, ErrorCode::Offline);
    assert!(unavailable.retryable);
    assert_eq!(status_error(504, None).unwrap().code, ErrorCode::Timeout);
}

#[test]
fn a_login_body_never_follows_a_redirect_to_another_origin() {
    for status in [307, 308] {
        let rt = FakeRuntime::new();
        let fake = Fake::new(rt.clone(), move |seen| {
            reply(&seen, status, &[("Location", "https://b.example/login")], Vec::new())
        });
        let net = net_with(fake.clone(), rt.clone());
        let mut req = request(Method::Post, "https://a.example/login", Service::Source(SourceId(7)));
        req.body = Body::text("private input");
        let error = rt.block_on(net.send(req)).unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert_eq!(fake.seen().len(), 1);
        assert!(!error.message.contains("private input"));
    }
}

#[test]
fn redirects_are_followed_carefully() {
    // At most five redirects.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        reply(&seen, 302, &[("Location", "/next")], Vec::new())
    });
    let net = net_with(fake.clone(), rt.clone());
    let error = rt
        .block_on(net.send(request(Method::Get, "http://example.test/start", Service::Lrclib)))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(fake.seen().len(), 6);

    // Never https -> http.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        reply(&seen, 302, &[("Location", "http://example.test/next")], Vec::new())
    });
    let net = net_with(fake.clone(), rt.clone());
    let error = rt
        .block_on(net.send(request(Method::Get, "https://example.test/start", Service::Lrclib)))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(fake.seen().len(), 1);

    // Authorization and cookies are not sent to another host.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        if seen.url.host_str() == Some("a.example") {
            reply(&seen, 302, &[("Location", "https://b.example/two")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"done".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "https://a.example/one", Service::Lrclib);
    req.headers.insert("authorization", "Bearer secret");
    req.headers.insert("cookie", "sid=1");
    req.headers.insert("x-keep", "yes");
    let response = rt.block_on(net.send(req)).unwrap();
    assert_eq!(response.body, b"done");
    let seen = fake.seen();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[1].url.host_str(), Some("b.example"));
    assert!(!seen[1].headers.contains("authorization"));
    assert!(!seen[1].headers.contains("cookie"));
    assert_eq!(seen[1].headers.get("x-keep"), Some("yes"));

    // Within one origin they stay.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        if seen.url.path() == "/one" {
            reply(&seen, 302, &[("Location", "/two")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"same".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Get, "https://c.example/one", Service::Lrclib);
    req.headers.insert("authorization", "Bearer keep");
    assert_eq!(rt.block_on(net.send(req)).unwrap().body, b"same");
    assert_eq!(fake.seen()[1].headers.get("authorization"), Some("Bearer keep"));

    // 303 changes POST to GET; 307 keeps the method and body.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        if seen.url.path() == "/old" {
            reply(&seen, 303, &[("Location", "/new")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"new".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Post, "http://m.example/old", Service::Lrclib);
    req.body = Body::bytes(b"payload".to_vec());
    assert_eq!(rt.block_on(net.send(req)).unwrap().body, b"new");
    let seen = fake.seen();
    assert_eq!(seen[1].method, Method::Get);
    assert!(seen[1].body.is_empty());

    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        if seen.url.path() == "/old" {
            reply(&seen, 307, &[("Location", "/new")], Vec::new())
        } else {
            reply(&seen, 200, &[], b"kept".to_vec())
        }
    });
    let net = net_with(fake.clone(), rt.clone());
    let mut req = request(Method::Post, "http://p.example/old", Service::Lrclib);
    req.body = Body::bytes(b"payload".to_vec());
    assert_eq!(rt.block_on(net.send(req)).unwrap().body, b"kept");
    let seen = fake.seen();
    assert_eq!(seen[1].method, Method::Post);
    assert_eq!(seen[1].body, b"payload");

    // A location that is missing or points elsewhere for a widget is refused.
    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| reply(&seen, 302, &[], Vec::new()));
    let net = net_with(fake.clone(), rt.clone());
    let error = rt
        .block_on(net.send(request(Method::Get, "http://x.example/", Service::Lrclib)))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(fake.seen().len(), 1);

    let rt = FakeRuntime::new();
    let fake = Fake::new(rt.clone(), |seen| {
        reply(&seen, 302, &[("Location", "http://other.example/")], Vec::new())
    });
    let net = net_with(fake.clone(), rt.clone());
    let error = rt
        .block_on(net.send(request(
            Method::Get,
            "http://widget.example/",
            Service::Widget(WidgetId("dev.example.clock".into())),
        )))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(fake.seen().len(), 1);
}

#[test]
fn certificate_fingerprints_are_scoped_to_service_and_host() {
    let rules = CertificateRules::new();
    let source = Service::Source(SourceId(7));
    rules.accept(source.clone(), "Music.Example.test.", "AB:CD:01");
    assert!(rules.accepts(&source, "music.example.test", "abcd01"));
    assert!(!rules.accepts(&Service::Source(SourceId(8)), "music.example.test", "abcd01"));
    assert!(!rules.accepts(&source, "other.example.test", "abcd01"));
    rules.revoke(&source, "music.example.test", "abcd01");
    assert!(!rules.accepts(&source, "music.example.test", "abcd01"));
}

#[test]
fn two_kinds_of_encryption() {
    // Like the full desktop build: a provider is already installed before Net::new runs.
    #[expect(deprecated, reason = "the provider that `Net` brings")]
    let _ = rustls::crypto::ring::default_provider().install_default();
    install_crypto_provider();
    let rt: Arc<dyn Runtime> = FakeRuntime::new();
    let net = Net::new(NetConfig::default(), rt);
    let config = net.tls_config(Service::Relay).unwrap();
    let client = reqwest::Client::builder()
        .tls_backend_preconfigured(config)
        .build()
        .unwrap();
    drop(client);
    assert!(rustls::crypto::CryptoProvider::get_default().is_some());
    assert!(net.certificate_verifier(Service::Relay).is_ok());
}

struct TokioRuntime;

impl Runtime for TokioRuntime {
    fn spawn(&self, _name: &'static str, task: BoxFut<'static, ()>) -> TaskHandle {
        let handle = tokio::spawn(task).abort_handle();
        TaskHandle::new(move || handle.abort())
    }

    fn sleep_ms(&self, ms: u64) -> BoxFut<'static, ()> {
        Box::pin(async move {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        })
    }

    fn unix_ms(&self) -> au_contracts::ids::UnixMs {
        0
    }

    fn mono_ms(&self) -> u64 {
        0
    }
}

#[tokio::test]
async fn public_only_checks_a_resolved_name_before_connecting() {
    let server = FixtureServer::start(vec![Route::new("/", b"home".to_vec())]).await;
    let port = Url::parse(&server.url()).unwrap().port().unwrap();
    let rt: Arc<dyn Runtime> = Arc::new(TokioRuntime);
    let net = Net::new(NetConfig::default(), rt);
    let mut req = Request::get(url(&format!("http://localhost:{port}/")), Service::Lrclib);
    req.public_only = true;
    let error = net.send(req).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn real_loopback_round_trip() {
    let server = FixtureServer::start(vec![
        Route::new("/hello", b"hello".to_vec()).kind("text/plain"),
        Route::new("/redirect", Vec::new())
            .status(302)
            .header("Location", "/hello"),
        Route::new("/missing", Vec::new()).status(404),
        Route::new("/echo", Vec::new()).echo(),
        Route::new("/big", vec![7u8; 100_000]),
    ])
    .await;
    let rt: Arc<dyn Runtime> = Arc::new(TokioRuntime);
    let net = Net::new(NetConfig::default(), rt);
    let base = server.url();

    let hello = Request::get(url(&format!("{base}/hello")), Service::Lrclib);
    let response = net.send(hello).await.unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"hello");
    assert_eq!(response.text().unwrap(), "hello");
    assert_eq!(response.headers.get("content-type"), Some("text/plain"));
    let seen = server.requests();
    let agent = format!("Aurestia/{}", env!("CARGO_PKG_VERSION"));
    assert_eq!(seen.last().unwrap().header("user-agent"), Some(agent.as_str()));

    let mut redirect = Request::get(url(&format!("{base}/redirect")), Service::Lrclib);
    redirect.headers.insert("authorization", "Bearer keep");
    let response = net.send(redirect).await.unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"hello");
    let seen = server.requests();
    assert_eq!(seen.last().unwrap().target, "/hello");
    assert_eq!(seen.last().unwrap().header("authorization"), Some("Bearer keep"));

    let mut post = Request::new(Method::Post, url(&format!("{base}/echo")), Service::Lrclib);
    post.body = Body::bytes(b"payload".to_vec());
    post.headers.insert("content-type", "text/plain");
    let response = net.send(post).await.unwrap();
    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"payload");

    let missing = Request::get(url(&format!("{base}/missing")), Service::Lrclib);
    assert_eq!(net.send(missing).await.unwrap_err().code, ErrorCode::NotFound);

    let mut big = Request::get(url(&format!("{base}/big")), Service::Lrclib);
    big.max_bytes = Some(1_000);
    assert_eq!(net.send(big).await.unwrap_err().code, ErrorCode::InvalidInput);
}
