//! The small web server for tests: real sockets on this computer only.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use std::time::{Duration, Instant};

use au_testkit::{FixtureServer, Route, audio_files};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

struct Answer {
    status: u16,
    head: String,
    body: Vec<u8>,
}

async fn ask(server: &FixtureServer, request: &str) -> Answer {
    let address = server.url().replace("http://", "");
    let mut socket = TcpStream::connect(&address).await.unwrap();
    let (head, body) = request.split_once("\n\n").unwrap_or((request, ""));
    let text = head.replace('\n', "\r\n") + "\r\nHost: " + &address + "\r\nConnection: close\r\n\r\n" + body;
    socket.write_all(text.as_bytes()).await.unwrap();
    let mut all = Vec::new();
    let _ = socket.read_to_end(&mut all).await; // a connection that is cut off ends here as well
    let end = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&all[..end]).to_ascii_lowercase();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    Answer {
        status,
        head,
        body: all[end + 4..].to_vec(),
    }
}

#[tokio::test]
async fn server_serves_ranges() {
    let song: Vec<u8> = (0..1000_u32).map(|n| n as u8).collect();
    let routes = vec![
        Route::new("/song", song.clone()).kind("audio/flac"),
        Route::new("/cut", song.clone()).cut_after(500),
    ];
    let server = FixtureServer::start(routes).await;

    let whole = ask(&server, "GET /song?t=1 HTTP/1.1").await;
    assert_eq!((whole.status, whole.body.len()), (200, 1000));
    assert!(whole.head.contains("accept-ranges: bytes") && whole.head.contains("content-type: audio/flac"));

    let part = ask(&server, "GET /song HTTP/1.1\nRange: bytes=100-199").await;
    assert_eq!((part.status, part.body.as_slice()), (206, &song[100..200]));
    assert!(part.head.contains("content-range: bytes 100-199/1000"), "{}", part.head);
    let rest = ask(&server, "GET /song HTTP/1.1\nRange: bytes=900-").await;
    assert_eq!((rest.status, rest.body.as_slice()), (206, &song[900..]));
    let tail = ask(&server, "GET /song HTTP/1.1\nRange: bytes=-10").await;
    assert_eq!((tail.status, tail.body.as_slice()), (206, &song[990..]));
    assert_eq!(ask(&server, "GET /song HTTP/1.1\nRange: bytes=1000-").await.status, 416);

    let cut = ask(&server, "GET /cut HTTP/1.1").await;
    assert!(cut.head.contains("content-length: 1000"), "it promises everything");
    assert_eq!(cut.body.len(), 500, "and drops the connection");
    assert_eq!(ask(&server, "GET /nothing HTTP/1.1").await.status, 404);

    let seen: Vec<_> = server
        .requests()
        .iter()
        .map(|r| format!("{} {}", r.method, r.target))
        .collect();
    assert_eq!((seen[0].as_str(), seen.len()), ("GET /song?t=1", 7));
    assert_eq!(server.requests()[1].header("range"), Some("bytes=100-199"));
}

#[tokio::test]
async fn server_can_be_slow_and_picky() {
    let routes = vec![
        Route::new("/slow", "late").delay_ms(150),
        Route::new("/no", "who are you?")
            .status(401)
            .header("WWW-Authenticate", "Basic"),
        Route::new("/say", "").echo(),
    ];
    let server = FixtureServer::start(routes).await;
    let started = Instant::now();
    assert_eq!(ask(&server, "GET /slow HTTP/1.1").await.body, b"late");
    assert!(started.elapsed() >= Duration::from_millis(150));
    let no = ask(&server, "GET /no HTTP/1.1").await;
    assert!(no.status == 401 && no.head.contains("www-authenticate: basic"));
    let said = ask(&server, "POST /say HTTP/1.1\nContent-Length: 5\n\nhello").await;
    assert_eq!(said.body, b"hello");
    assert_eq!(server.requests()[2].body, b"hello");
}

#[tokio::test]
async fn partial_responses_keep_their_promised_length() {
    let server = FixtureServer::start(vec![
        Route::new("/clip", "abcdefg").cut_after(2),
        Route::new("/empty", ""),
        Route::new("/again", "abcdefg"),
    ])
    .await;
    let cut = ask(&server, "GET /clip HTTP/1.1\nRange: bytes=2-99").await;
    assert_eq!((cut.status, cut.body.as_slice()), (206, &b"cd"[..]));
    assert!(cut.head.contains("content-range: bytes 2-6/7"));
    assert!(cut.head.contains("content-length: 5"));
    let head = ask(&server, "HEAD /clip HTTP/1.1").await;
    assert!(head.body.is_empty());
    assert!(head.head.contains("content-length: 7"));
    let whole = ask(&server, "GET /again HTTP/1.1\nrAnGe: bytes=-300").await;
    assert_eq!((whole.status, whole.body.as_slice()), (206, &b"abcdefg"[..]));
    for bad in ["8-", "6-3", "-0", "0-1,5-6", "", "+0-"] {
        let request = format!("GET /clip HTTP/1.1\nRange: bytes={bad}");
        let answer = ask(&server, &request).await;
        assert_eq!(answer.status, 416, "{bad}");
        assert!(answer.head.contains("content-range: bytes */7"));
        assert!(answer.body.is_empty());
    }
    assert_eq!(ask(&server, "GET /empty HTTP/1.1\nRange: bytes=-3").await.status, 416);
}

#[tokio::test]
async fn malformed_requests_do_not_break_the_next_connection() {
    let server = FixtureServer::start(vec![Route::new("/say", "").echo()]).await;
    for length in ["xyz", "1048577", "0\nContent-Length: 0"] {
        let request = format!("POST /say HTTP/1.1\nContent-Length: {length}");
        assert_eq!(ask(&server, &request).await.status, 400);
    }
    let response = ask(&server, "POST /say HTTP/1.1\nContent-Length: 5\n\na\nb\nc").await;
    assert_eq!(response.body, b"a\nb\nc");
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].header("connection"), Some("close"));
    assert!(seen[0].header("host").is_some());
}

#[test]
fn wav_is_a_wav() {
    let sine = audio_files::sine(440.0, 0.5, 48_000);
    assert_eq!(sine.len(), 24_000);
    assert!(sine.iter().all(|s| s.abs() <= 1.0) && sine.iter().any(|s| s.abs() > 0.4));
    let turns = sine.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!(
        (219..=221).contains(&turns),
        "440 turns a second, {turns} in half of one"
    );
    let wav = audio_files::wav(&sine, 48_000, 1);
    assert_eq!(
        (&wav[..4], &wav[8..16], wav.len()),
        (&b"RIFF"[..], &b"WAVEfmt "[..], 44 + 48_000)
    );
}

#[test]
fn every_sound_file_is_there() {
    for name in audio_files::NAMES {
        let bytes = std::fs::read(audio_files::fixture(name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        let start: &[u8] = match name.rsplit('.').next().unwrap() {
            "flac" => b"fLaC",
            "opus" | "ogg" => b"OggS",
            "mp3" => b"ID3",
            "m4a" => b"ftyp",
            other => panic!("{other}?"),
        };
        assert!(
            bytes.windows(start.len()).take(8).any(|w| w == start),
            "{name} is something else"
        );
    }
    let all: u64 = audio_files::NAMES
        .iter()
        .map(|n| std::fs::metadata(audio_files::fixture(n)).unwrap().len())
        .sum();
    assert!(all < 400_000, "{all} bytes");
}
