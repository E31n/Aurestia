//! A loopback HTTP server for exercising real clients with repeatable failure modes.

use std::io::{self, ErrorKind};
use std::net::Ipv4Addr;
use std::ops::Range;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{sleep, timeout};

use crate::lock;

type Headers = Vec<(String, String)>;

pub struct Route {
    path: String,
    bytes: Vec<u8>,
    status: u16,
    headers: Headers,
    delay_ms: u64,
    cutoff: Option<usize>,
    echo: bool,
}

impl Route {
    pub fn new(path: &str, bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            path: path.into(),
            bytes: bytes.into(),
            status: 200,
            headers: Vec::new(),
            delay_ms: 0,
            cutoff: None,
            echo: false,
        }
    }

    pub fn kind(self, content_type: &str) -> Self {
        self.header("Content-Type", content_type)
    }

    pub fn header(mut self, key: &str, value: &str) -> Self {
        self.headers.push((key.into(), value.into()));
        self
    }

    pub fn status(mut self, code: u16) -> Self {
        self.status = code;
        self
    }

    pub fn delay_ms(mut self, ms: u64) -> Self {
        self.delay_ms = ms;
        self
    }

    /// Advertise the full size but close after this many bytes of the requested range.
    pub fn cut_after(mut self, bytes: usize) -> Self {
        self.cutoff = Some(bytes);
        self
    }

    pub fn echo(mut self) -> Self {
        self.echo = true;
        self
    }
}

#[derive(Clone)]
pub struct Recorded {
    pub method: String,
    pub target: String,
    pub headers: Headers,
    pub body: Vec<u8>,
}

impl Recorded {
    pub fn header(&self, key: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Default)]
struct Server {
    routes: Vec<Route>,
    seen: Mutex<Vec<Recorded>>,
}

pub struct FixtureServer {
    url: String,
    server: Arc<Server>,
    task: JoinHandle<()>,
}

impl FixtureServer {
    pub async fn start(routes: Vec<Route>) -> Self {
        Self::try_start(routes)
            .await
            .unwrap_or_else(|e| panic!("cannot start loopback fixture server: {e}"))
    }

    pub async fn try_start(routes: Vec<Route>) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let url = format!("http://{}", listener.local_addr()?);
        let server = Arc::new(Server {
            routes,
            ..Default::default()
        });
        let task = tokio::spawn(listen(listener, server.clone()));
        Ok(Self { url, server, task })
    }

    pub fn url(&self) -> String {
        self.url.clone()
    }
    pub fn requests(&self) -> Vec<Recorded> {
        lock(&self.server.seen).clone()
    }
}

impl Drop for FixtureServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn listen(listener: TcpListener, server: Arc<Server>) {
    // A slow route must not block a second request. Dropping the set stops all clients.
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            result = listener.accept(), if clients.len() < 64 => {
                let Ok((stream, _)) = result else { return };
                let server = server.clone();
                clients.spawn(async move { serve(stream, &server).await });
            }
            _ = clients.join_next(), if !clients.is_empty() => {}
        }
    }
}

fn invalid() -> io::Error {
    io::Error::from(ErrorKind::InvalidData)
}

async fn read_request(stream: &mut TcpStream) -> io::Result<Recorded> {
    let mut input = BufReader::new(stream);
    let mut head = String::new();
    // Support a single Content-Length request. Both allocations have hard limits.
    let mut limited = (&mut input).take(64 * 1024);
    while !head.ends_with("\r\n\r\n") {
        if limited.read_line(&mut head).await? == 0 {
            return Err(invalid());
        }
    }
    let mut lines = head.lines();
    let mut first = lines.next().ok_or_else(invalid)?.split_ascii_whitespace();
    let method = first.next().ok_or_else(invalid)?.to_owned();
    let target = first.next().ok_or_else(invalid)?.to_owned();
    if !matches!(first.next(), Some("HTTP/1.0" | "HTTP/1.1")) || first.next().is_some() {
        return Err(invalid());
    }
    let mut headers = Vec::new();
    let mut length = None;
    for line in lines.take_while(|s| !s.is_empty()) {
        let (key, value) = line.split_once(':').ok_or_else(invalid)?;
        let value = value.trim();
        if key.eq_ignore_ascii_case("transfer-encoding") {
            return Err(invalid());
        }
        if key.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(invalid());
            }
            length = Some(
                value
                    .parse::<usize>()
                    .ok()
                    .filter(|n| *n <= 1024 * 1024)
                    .ok_or_else(invalid)?,
            );
        }
        headers.push((key.into(), value.into()));
    }
    let mut body = vec![0; length.unwrap_or(0)];
    input.read_exact(&mut body).await?;
    Ok(Recorded {
        method,
        target,
        headers,
        body,
    })
}

/// One inclusive HTTP byte range, converted to a half-open Rust range.
fn byte_range(header: &str, len: usize) -> Option<Range<usize>> {
    let (unit, range) = header.split_once('=')?;
    if !unit.eq_ignore_ascii_case("bytes") || len == 0 {
        return None;
    }
    let (start, end) = range.trim().split_once('-')?;
    let number = |s: &str| {
        s.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| s.parse::<usize>().ok())
            .flatten()
    };
    if start.is_empty() {
        let suffix = number(end)?;
        return (suffix > 0).then_some(len.saturating_sub(suffix)..len);
    }
    let start = number(start)?;
    let end = if end.is_empty() {
        len
    } else {
        number(end)?.saturating_add(1).min(len)
    };
    (start < end).then_some(start..end)
}

async fn serve(mut stream: TcpStream, server: &Server) -> io::Result<()> {
    let Ok(Ok(request)) = timeout(Duration::from_secs(5), read_request(&mut stream)).await else {
        return stream
            .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
    };
    let path = request.target.split('?').next().unwrap_or_default();
    lock(&server.seen).push(request.clone());
    let Some(route) = server.routes.iter().find(|route| route.path == path) else {
        return stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
    };
    if route.delay_ms > 0 {
        sleep(Duration::from_millis(route.delay_ms)).await;
    }

    let bytes = if route.echo { &request.body } else { &route.bytes };
    let len = bytes.len();
    let mut range = 0..len;
    let mut status = route.status;
    let mut fields = String::from("Connection: close\r\nAccept-Ranges: bytes\r\n");
    if status == 200
        && request.method == "GET"
        && let Some(header) = request.header("Range")
    {
        if let Some(part) = byte_range(header, len) {
            status = 206;
            fields.push_str(&format!(
                "Content-Range: bytes {}-{}/{len}\r\n",
                part.start,
                part.end - 1
            ));
            range = part;
        } else {
            status = 416;
            fields.push_str(&format!("Content-Range: bytes */{len}\r\n"));
            range = 0..0;
        }
    }
    for (key, value) in &route.headers {
        fields.push_str(&format!("{key}: {value}\r\n"));
    }
    let response = format!(
        "HTTP/1.1 {status} Fixture\r\n{fields}Content-Length: {}\r\n\r\n",
        range.len()
    );
    stream.write_all(response.as_bytes()).await?;
    if request.method != "HEAD" {
        let size = route.cutoff.unwrap_or(range.len()).min(range.len());
        stream.write_all(&bytes[range.start..range.start + size]).await?;
    }
    stream.shutdown().await
}
