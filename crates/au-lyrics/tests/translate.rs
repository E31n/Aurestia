//! Translation with invented lines and an in-memory HTTP client.
#![cfg(test)]
#![cfg(feature = "finder")]
#![cfg(not(target_family = "wasm"))]

use std::sync::{Arc, Mutex};

use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::library::{KeyedName, KeyedTrack};
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};
use au_contracts::platform::{Secret, Service};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_contracts::rt::{BoxFut, Runtime};
use au_lyrics::lrc::parse_lrc;
use au_lyrics::lrclib::{HttpClient, client_name};
use au_lyrics::translate::{LibreTranslate, MyMemory, Translator, fill};
use au_net::http::{Headers, Method, Request, Response};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, StoredLyrics, WordLine};
use au_store::sources::SourceRepo;
use au_testkit::{FakeRuntime, START, library};
use serde_json::{Value, json};

#[derive(Default)]
struct Fixture {
    calls: Mutex<Vec<Request>>,
    reply: Mutex<Value>,
}

impl HttpClient for Fixture {
    fn send(&self, request: Request) -> BoxFut<'_, Result<Response, CoreError>> {
        assert_eq!(request.service, Service::Translate);
        assert_eq!(request.headers.get("user-agent"), Some(client_name().as_str()));
        let response = Response {
            url: request.url.clone(),
            body: serde_json::to_vec(&*self.reply.lock().unwrap()).unwrap(),
            headers: Headers::new(),
            status: 200,
        };
        self.calls.lock().unwrap().push(request);
        Box::pin(std::future::ready(Ok(response)))
    }
}

struct Kit {
    rt: Arc<FakeRuntime>,
    db: Db,
    media: MediaRepo,
    track: TrackId,
    http: Arc<Fixture>,
}

impl Kit {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .unwrap();
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Test".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, START)).unwrap();
        let repo = LibraryRepo::new(db.clone());
        let song = KeyedTrack {
            remote: library(91, 1).remove(0),
            key: "paper-sails".into(),
            sort_title: "sails".into(),
            artists: vec![KeyedName {
                name: "Invented".into(),
                key: "invented".into(),
            }],
            album: None,
            reading: String::new(),
        };
        rt.block_on(repo.upsert(source, vec![song])).unwrap();
        let track = rt.block_on(repo.find_by_match_key("paper-sails")).unwrap().unwrap().id;
        Self {
            rt,
            media: MediaRepo::new(db.clone()),
            db,
            track,
            http: Arc::default(),
        }
    }

    fn memory(&self) -> MyMemory {
        MyMemory::new(self.http.clone(), self.db.clone(), self.rt.clone())
    }

    fn answer(&self, text: &str) {
        *self.http.reply.lock().unwrap() = json!({"responseStatus":200, "responseData":{"translatedText":text}});
    }

    fn run(&self, text: &str, to: &str, asked: bool) -> Vec<Option<String>> {
        let mut doc = parse_lrc(text);
        let service = self.memory();
        let translator = asked.then_some(&service as &dyn Translator);
        self.rt
            .block_on(fill(
                &self.media,
                self.track,
                &mut doc,
                to,
                translator,
                self.rt.unix_ms(),
            ))
            .unwrap();
        doc.lines.into_iter().map(|line| line.translation).collect()
    }
}

#[test]
fn free_sources_first() {
    let kit = Kit::new();
    let mut doc = parse_lrc("紙の舟");
    doc.lines[0].translation = Some("A paper boat".into());
    kit.rt
        .block_on(fill(&kit.media, kit.track, &mut doc, "en", Some(&kit.memory()), START))
        .unwrap();
    assert_eq!(doc.lines[0].translation.as_deref(), Some("A paper boat"));

    let row = StoredLyrics {
        track: kit.track,
        origin: LyricsOrigin::Lrclib,
        lang: Some("en".into()),
        format: LyricsFormat::Lrc,
        body: "[00:01]A silver dock\n[00:02]The brass pier".into(),
        lines: vec![
            WordLine {
                start_ms: Some(1000),
                text: "A silver dock".into(),
            },
            WordLine {
                start_ms: Some(2000),
                text: "The brass pier".into(),
            },
        ],
        chosen: false,
        offset_ms: 0,
        fetched_at: START,
    };
    kit.rt.block_on(kit.media.save_lyrics(row)).unwrap();
    let lines = kit.run("[00:02]真鍮の桟橋", "en", true);
    assert_eq!(lines[0].as_deref(), Some("The brass pier"));
    assert!(kit.http.calls.lock().unwrap().is_empty());
    assert_eq!(kit.rt.block_on(kit.media.lyrics(kit.track)).unwrap().len(), 1);
}

#[test]
fn line_count_always_matches() {
    let kit = Kit::new();
    kit.answer("One answer without separators");
    let lines = kit.run("紙の舟\n♪\n紙の舟\n銀の波止場\nAn amber buoy", "en", true);
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[0], lines[2]);
    assert!(lines[0].is_some() && lines[3].is_some());
    assert!(lines[1].is_none() && lines[4].is_none());
    let calls = kit.http.calls.lock().unwrap();
    assert_eq!(calls.len(), 3, "one batch, then two unique lines");
    for call in calls.iter() {
        let pairs: Vec<_> = call.url.query_pairs().collect();
        assert_eq!(pairs.len(), 2);
        assert_eq!(pairs[0].0, "q");
        assert_eq!(pairs[1].1, "ja|en");
        assert!(!pairs[0].1.contains("amber") && !pairs[0].1.contains('♪'));
        assert!(pairs[0].1.matches("紙の舟").count() <= 1);
    }
}

#[test]
fn successful_batch_preserves_order_and_skips_blanks() {
    let kit = Kit::new();
    kit.answer("Paper boat ⟪◆⟫ Silver pier");
    let lines = kit.run("[00:01]紙の舟\n[00:02]\n[00:03]銀の桟橋\n[00:04]紙の舟", "en", true);
    assert_eq!(
        lines.iter().map(Option::as_deref).collect::<Vec<_>>(),
        [Some("Paper boat"), None, Some("Silver pier"), Some("Paper boat")]
    );
    let calls = kit.http.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].url.query_pairs().next().unwrap().1, "紙の舟 ⟪◆⟫ 銀の桟橋");
}

#[test]
fn errors_keep_existing_translations() {
    let kit = Kit::new();
    let mut doc = parse_lrc("銀の門\n銀の門\n青い港");
    doc.lines[0].translation = Some("Silver gate".into());
    *kit.http.reply.lock().unwrap() = json!({"responseStatus":500});
    let error = kit
        .rt
        .block_on(fill(&kit.media, kit.track, &mut doc, "en", Some(&kit.memory()), START))
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Corrupt);
    assert_eq!(doc.lines[0].translation.as_deref(), Some("Silver gate"));
    assert_eq!(doc.lines[1].translation, doc.lines[0].translation);
    assert!(doc.lines[2].translation.is_none());
    assert_eq!(
        kit.http.calls.lock().unwrap()[0].url.query_pairs().next().unwrap().1,
        "青い港"
    );
}

#[test]
fn cached_forever_per_language() {
    let kit = Kit::new();
    kit.answer("Seven paper docks");
    let first = kit.run("七つの紙の港", "en", true);
    kit.rt.advance_ms(1000 * 86_400_000);
    kit.rt.block_on(kit.media.clear_lyrics(kit.track)).unwrap();
    kit.answer("Sept quais de papier");
    assert_eq!(kit.run("七つの紙の港", "en", true), first);
    assert_eq!(
        kit.run("七つの紙の港", "fr", true)[0].as_deref(),
        Some("Sept quais de papier")
    );
    kit.answer("Two paper docks");
    assert_eq!(
        kit.run("二つの紙の港", "en", true)[0].as_deref(),
        Some("Two paper docks")
    );
    assert_eq!(kit.run("七つの紙の港", "en", true), first);
    assert_eq!(kit.http.calls.lock().unwrap().len(), 3);
}

#[test]
fn daily_limit_is_explained() {
    let kit = Kit::new();
    *kit.http.reply.lock().unwrap() = json!({"responseStatus": "429", "quotaFinished": true});
    let lines = ["銀の波止場".to_owned()];
    for _ in 0..2 {
        let error = kit
            .rt
            .block_on(kit.memory().translate(&lines, Some("ja"), "en"))
            .unwrap_err();
        assert!(matches!(error.code, ErrorCode::RateLimited { .. }));
        assert!(error.message.contains("tomorrow"));
    }
    assert_eq!(kit.http.calls.lock().unwrap().len(), 1);
    kit.rt.advance_ms(86_400_000);
    kit.answer("A silver dock");
    assert_eq!(kit.run(&lines[0], "en", true)[0].as_deref(), Some("A silver dock"));
    assert_eq!(kit.http.calls.lock().unwrap().len(), 2);
}

#[test]
fn never_without_asking() {
    let kit = Kit::new();
    assert_eq!(kit.run("紙の舟", "en", false), [None]);
    assert!(kit.http.calls.lock().unwrap().is_empty());
}

#[test]
fn long_lines_split_only_at_utf8_boundaries() {
    let kit = Kit::new();
    kit.answer("dock");
    let text = "港".repeat(200);
    let lines = kit.run(&text, "en", true);
    assert_eq!(lines.len(), 1);
    let calls = kit.http.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    let mut joined = String::new();
    for request in calls.iter() {
        let q = request.url.query_pairs().next().unwrap().1;
        assert!(q.len() <= 500);
        joined.push_str(&q);
    }
    assert_eq!(joined, text);
}

#[test]
fn libre_key_only_in_body() {
    let kit = Kit::new();
    *kit.http.reply.lock().unwrap() = json!({"translatedText":["A cobalt pier"]});
    let libre = LibreTranslate::new(
        kit.http.clone(),
        "https://example.invalid/mine",
        Some(Secret::new("test-key")),
    )
    .unwrap();
    let result = kit
        .rt
        .block_on(libre.translate(&["青い桟橋".into()], Some("ja"), "en"))
        .unwrap();
    assert_eq!(result, ["A cobalt pier"]);
    let calls = kit.http.calls.lock().unwrap();
    assert_eq!(calls[0].method, Method::Post);
    assert_eq!(calls[0].url.as_str(), "https://example.invalid/mine/translate");
    let body: Value = serde_json::from_slice(calls[0].body.as_bytes()).unwrap();
    assert_eq!(
        body,
        json!({"q":["青い桟橋"],"source":"ja","target":"en","format":"text","api_key":"test-key"})
    );
}
