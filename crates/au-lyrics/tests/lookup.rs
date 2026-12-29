//! Lyrics of slowed versions, and of songs whose title was translated.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]
#![cfg(feature = "finder")]

use std::sync::Mutex;

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::lyrics::SyncLevel;
use au_contracts::rt::BoxFut;
use au_lyrics::lrclib::{HttpClient, Lookup, Lrclib, LyricsPayload, Query};
use au_net::http::{Headers, Request, Response};
use serde_json::{Value, json};

/// Answers by what the address contains.
struct Net(Vec<(&'static str, Value)>, Mutex<Vec<String>>);

impl Net {
    fn new(answers: Vec<(&'static str, Value)>) -> Self {
        Self(answers, Mutex::default())
    }

    fn asked(&self) -> Vec<String> {
        self.1.lock().unwrap().clone()
    }

    async fn look(&self, title: &str, seconds: u32, thorough: bool) -> Lookup {
        let query = Query {
            artist: "Harbor Trio".into(),
            title: title.into(),
            album: None,
            duration_ms: seconds * 1000,
        };
        Lrclib::new().lookup(self, &query, thorough).await.expect("an answer")
    }
}

impl HttpClient for Net {
    fn send(&self, request: Request) -> BoxFut<'_, Result<Response, CoreError>> {
        let url = request.url.to_string();
        let found = self.0.iter().find(|(part, _)| url.contains(part));
        let answer = match found {
            Some((_, value)) => Ok(Response {
                status: 200,
                url: request.url,
                headers: Headers::new(),
                body: value.to_string().into_bytes(),
            }),
            None => Err(CoreError::new(ErrorCode::NotFound, "nothing there")),
        };
        self.1.lock().unwrap().push(url);
        Box::pin(std::future::ready(answer))
    }
}

/// Six lines, each `step` seconds after the one before.
fn timed(step: f64) -> String {
    (1..=6)
        .map(|n| {
            let at = f64::from(n) * step;
            format!("[{:02}:{:05.2}]line {n}\n", (at / 60.0) as u32, at % 60.0)
        })
        .collect()
}

fn entry(title: &str, seconds: f64, step: f64) -> Value {
    json!({"trackName":title,"artistName":"Harbor Trio","duration":seconds,"syncedLyrics":timed(step)})
}

fn found(lookup: Lookup) -> LyricsPayload {
    match lookup {
        Lookup::Found(payload) => payload,
        _ => panic!("there should be lyrics"),
    }
}

#[tokio::test]
async fn a_slowed_song_loses_the_times_of_the_normal_one() {
    let title = "Paper Lanterns (Slowed + Reverb)";
    let versions = json!([entry("Paper Lanterns", 200.0, 20.0), entry(title, 240.0, 20.0)]);
    let net = Net::new(vec![
        ("/api/get", entry(title, 240.0, 20.0)),
        ("/api/search", versions.clone()),
    ]);
    let payload = found(net.look(title, 240, true).await);
    assert_eq!(payload.doc.sync, SyncLevel::None);
    assert_eq!(payload.doc.lines.len(), 6);
    assert_eq!(payload.body.lines().next(), Some("line 1"));
    assert!(
        net.asked()[1].contains("track_name=Paper+Lanterns&") || net.asked()[1].ends_with("track_name=Paper+Lanterns")
    );

    // Somebody timed this version by itself: a fifth slower.
    let net = Net::new(vec![("/api/get", entry(title, 240.0, 24.0)), ("/api/search", versions)]);
    assert_eq!(found(net.look(title, 240, true).await).doc.sync, SyncLevel::Line);
}

#[tokio::test]
async fn unrelated_recordings_cannot_remove_word_or_line_times() {
    let title = "Paper Lanterns (Slowed)";
    let mut other = entry("Paper Lanterns", 200.0, 20.0);
    other["artistName"] = json!("Another group");
    let net = Net::new(vec![
        ("/api/get", entry(title, 240.0, 20.0)),
        ("/api/search", json!([other, entry("Another title", 200.0, 20.0)])),
    ]);
    assert_eq!(found(net.look(title, 240, true).await).doc.sync, SyncLevel::Line);
}

#[tokio::test]
async fn a_partial_artist_name_cannot_select_another_recording() {
    let net = Net::new(vec![
        ("/api/search", json!([])),
        (
            "itunes.apple.com/search",
            json!({"results": [{
                "trackId": 4, "trackName": "Paper Lanterns", "artistName": "Harbor Trio Tribute",
                "trackTimeMillis": 200_000, "primaryGenreName": "J-Pop"
            }]}),
        ),
    ]);
    assert!(matches!(net.look("Paper Lanterns", 200, true).await, Lookup::NotFound));
    assert_eq!(net.asked().len(), 3);
}

#[tokio::test]
async fn other_songs_cost_no_more_requests() {
    let net = Net::new(vec![("/api/get", entry("Paper Lanterns", 200.0, 20.0))]);
    assert_eq!(
        found(net.look("Paper Lanterns", 200, true).await).doc.sync,
        SyncLevel::Line
    );
    assert_eq!(net.asked().len(), 1);
    // Lines after the end belong to a longer version.
    assert_eq!(
        found(net.look("Paper Lanterns", 90, true).await).doc.sync,
        SyncLevel::None
    );
    assert_eq!(net.asked().len(), 2);
}

/// The service refuses to be asked for a song of 0 seconds.
#[tokio::test]
async fn a_song_of_unknown_length_is_searched() {
    let versions = json!([
        entry("Paper Lanterns (Live)", 260.0, 20.0),
        entry("Paper Lanterns", 200.0, 20.0)
    ]);
    let net = Net::new(vec![("/api/search", versions)]);
    let payload = found(net.look("Paper Lanterns", 0, true).await);
    assert_eq!(payload.doc.sync, SyncLevel::Line);
    assert_eq!(net.asked().len(), 1);
    assert!(net.asked()[0].contains("/api/search"));

    let net = Net::new(vec![("/api/search", json!([entry("Other Song", 200.0, 20.0)]))]);
    assert!(matches!(net.look("Paper Lanterns", 0, false).await, Lookup::NotFound));
}

#[tokio::test]
async fn a_translated_title_is_looked_up_at_home() {
    let song = |title: &str, artist: &str, genre: &str| json!({"results":[{"trackId":4,"trackName":title,"artistName":artist,"trackTimeMillis":200_400,"primaryGenreName":genre}]});
    let title = "%E7%B4%99%E3%81%AE%E7%81%AF";
    let answers = vec![
        (
            "itunes.apple.com/search",
            song("Paper Lanterns", "Harbor Trio", "J-Pop"),
        ),
        (
            "itunes.apple.com/lookup?id=4&country=JP",
            song("紙の灯", "港トリオ", "J-Pop"),
        ),
        (title, entry("紙の灯", 200.0, 20.0)),
        ("/api/search", json!([])),
    ];
    let net = Net::new(answers.clone());
    assert_eq!(found(net.look("Paper Lanterns", 200, true).await).doc.lines.len(), 6);

    // Not while the library is searched in the background, not for another recording, and not when it has no other name.
    let net = Net::new(answers.clone());
    assert!(matches!(net.look("Paper Lanterns", 200, false).await, Lookup::NotFound));
    assert_eq!(net.asked().len(), 2);
    assert!(matches!(net.look("Paper Lanterns", 260, true).await, Lookup::NotFound));
    let net = Net::new(vec![
        ("itunes.apple.com/search", song("Paper Lanterns", "Harbor Trio", "Rock")),
        ("/api/search", json!([])),
    ]);
    assert!(matches!(net.look("Paper Lanterns", 200, true).await, Lookup::NotFound));
    assert_eq!(net.asked().len(), 3);
}

#[tokio::test]
async fn english_versions_beyond_the_first_page() {
    let original = json!({"trackName":"Pebbles","plainLyrics":"A pebble wears a tiny hat"});
    let translated = json!({"trackName":"Pebbles (English Translation)","plainLyrics":"Seven hats float by"});
    let other = json!({"trackName":"Other Pebbles (English)","plainLyrics":"Clouds fold up"});
    let net = Net::new(vec![
        ("Pebbles+English", json!([translated, other, translated])),
        ("Pebbles", Value::Array(vec![original; 20])),
    ]);
    let hits = Lrclib::new()
        .search(&net, "Harbor Trio", "Pebbles", None)
        .await
        .unwrap();
    assert_eq!(hits.len(), 21);
    assert_eq!(hits[20].title, "Pebbles (English Translation)");
    assert_eq!(net.asked().len(), 2);
}

#[tokio::test]
async fn translations_can_be_listed_on_another_album() {
    let net = Net::new(vec![
        (
            "Pebbles+English",
            json!([{"trackName":"Pebbles (English)","plainLyrics":"The marble moon rolls uphill"}]),
        ),
        (
            "Pebbles",
            json!([{"trackName":"Pebbles","plainLyrics":"Four bright circles blink"}]),
        ),
    ]);
    let hits = Lrclib::new()
        .search(&net, "Harbor Trio", "Pebbles", Some("Corners"))
        .await
        .unwrap();
    assert_eq!(hits.len(), 2);
    assert!(!net.asked()[1].contains("album_name"));
    let miss = Net::new(vec![("Pebbles", json!([]))]);
    assert!(
        Lrclib::new()
            .search(&miss, "Harbor Trio", "Pebbles", None)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(miss.asked().len(), 2);
    assert!(miss.asked()[1].ends_with("?track_name=Pebbles"));
}

#[tokio::test]
async fn manual_search_relaxes_soundtrack_credits_without_auto_selecting_a_cover() {
    let net = Net::new(vec![
        ("artist_name=", json!([])),
        ("Lanterns+English", json!([])),
        (
            "track_name=Paper+Lanterns",
            json!([{"artistName":"Studio Ensemble","trackName":"Paper Lanterns",
            "plainLyrics":"A paper boat carries the sun"}]),
        ),
    ]);
    let hits = Lrclib::new()
        .search(&net, "  Choir, Soloist ", " Paper Lanterns ", Some("Score"))
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].artist, "Studio Ensemble");
    assert!(net.asked()[1].ends_with("?track_name=Paper+Lanterns"));
    let before = net.asked().len();
    assert!(
        Lrclib::new()
            .search(&net, "Artist", "  ", None)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(net.asked().len(), before);
}
