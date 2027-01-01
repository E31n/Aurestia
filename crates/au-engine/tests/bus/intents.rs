//! Who gets what, and in which order.

use std::collections::{BTreeMap, BTreeSet};
use std::future::ready;

use au_contracts::engine::{
    ConnectSlice, EngineApi, Intent, PlaybackIntent, Query, QueryResult, SmartRules, TrackFilter, TrackSort,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::BoxFut;
use au_engine::spine::{EngineCx, Modules, Part, unfilled};
use serde_json::{Value, json};

use crate::{Kit, Seen, at_once, handling, no_loop, read, remove_bookmark, toggle, write};

fn volume(value: f32) -> Intent {
    Intent::Playback(PlaybackIntent::SetVolume { value })
}

#[test]
fn intents_run_in_order_per_domain() {
    let kit = Kit::new();
    let seen = Seen::<Intent>::default();
    let written = seen.clone();
    let engine = kit.engine(handling(move |_, intent| {
        write(&written, intent);
        ready(Ok(()))
    }));

    // The runtime gets its turn afterwards, so all of these wait.
    for step in 1..=1000 {
        engine.dispatch(volume(step as f32 / 1000.0));
    }
    kit.rt.run_until_idle();
    assert_eq!(read(&seen), [volume(1.0)]);

    let next = || Intent::Playback(PlaybackIntent::Next);
    for (id, intent) in (1..).zip([volume(0.0), toggle(), volume(0.2), volume(0.3), next(), next()]) {
        engine.dispatch(intent);
        engine.dispatch(remove_bookmark(id));
    }
    kit.rt.run_until_idle();
    let (library, player): (Vec<Intent>, Vec<Intent>) = read(&seen)
        .into_iter()
        .partition(|intent| matches!(intent, Intent::Library(_)));
    let quiet_first = [volume(0.0), toggle(), volume(0.3), next(), next()];
    assert_eq!(player, quiet_first, "the volume was down before the music began");
    assert_eq!(library, (1..=6).map(remove_bookmark).collect::<Vec<_>>());

    let seek = |ms, play, sequence| Intent::Playback(PlaybackIntent::SeekTo { ms, play, sequence });
    for intent in [seek(10, 1, 4), seek(20, 1, 5), seek(30, 1, 0), seek(40, 2, 6)] {
        engine.dispatch(intent);
    }
    kit.rt.run_until_idle();
    assert_eq!(
        read(&seen),
        [seek(30, 1, 5), seek(40, 2, 6)],
        "a seek bar still waits for number 5, and another play is another matter"
    );
}

#[test]
fn slow_domain_does_not_block_others() {
    let kit = Kit::new();
    let seen = Seen::<(Part, u64)>::default();
    let written = seen.clone();
    let engine = kit.engine(handling(move |cx, _| {
        let written = written.clone();
        async move {
            if cx.part() == Part::Library {
                cx.rt.sleep_ms(5000).await;
            }
            write(&written, (cx.part(), cx.rt.mono_ms()));
            Ok(())
        }
    }));
    engine.dispatch(remove_bookmark(1));
    engine.dispatch(toggle());
    kit.rt.advance_ms(5000);
    assert_eq!(read(&seen), [(Part::Playback, 0), (Part::Library, 5000)]);
}

/// Writes down who was asked.
pub struct Owners(pub Seen<&'static str>);

impl Modules for Owners {
    fn handle(&self, cx: EngineCx, _: Intent) -> BoxFut<'static, Result<(), CoreError>> {
        write(&self.0, cx.part().name());
        Box::pin(ready(Ok(())))
    }

    fn answer(&self, cx: EngineCx, _: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        write(&self.0, cx.part().name());
        Box::pin(ready(unfilled()))
    }
}

/// The kinds of intents, and the type under which the contract keeps their examples.
const KINDS: [(&str, &str); 13] = [
    ("playback", "PlaybackIntent"),
    ("queue", "QueueIntent"),
    ("library", "LibraryIntent"),
    ("playlist", "PlaylistIntent"),
    ("source", "SourceIntent"),
    ("lyrics", "LyricsIntent"),
    ("theme", "ThemeIntent"),
    ("home", "HomeIntent"),
    ("widget", "WidgetIntent"),
    ("download", "DownloadIntent"),
    ("settings", "SettingsIntent"),
    ("sound", "SoundIntent"),
    ("connect", "ConnectIntent"),
];

/// "Inside `au-engine`" in `plan/contracts/04-engine.md`.
fn owner(kind: &str, variant: &str) -> &'static str {
    match (kind, variant) {
        ("playback", "setLoop" | "sleep" | "stopAfterCurrent") | ("library", "setTrim") => "practice",
        ("queue", "switch" | "create" | "rename" | "delete") => "queues",
        ("playlist", "saveSmart") => "discovery",
        ("settings", "login" | "logout") => "scrobble",
        ("connect", "createRoom" | "joinRoom" | "leaveRoom" | "setRoom") => "together",
        ("playback", _) => "playback",
        ("queue", _) => "queue",
        ("library", _) => "library",
        ("playlist", _) => "playlists",
        ("source", _) => "sources",
        ("lyrics", _) => "lyrics",
        ("theme", _) => "theme",
        ("home", _) => "home",
        ("widget", _) => "widgets",
        ("download", _) => "downloads",
        ("settings", _) => "settings",
        ("sound", _) => "sound",
        ("connect", _) => "connect",
        _ => panic!("the table has no row for {kind}"),
    }
}

fn answerer(query: &str) -> &'static str {
    match query {
        "exportPreferences" | "previewRestore" => "settings",
        "queue" => "queue",
        // The table forgets the first of these. It belongs to those who can talk to a source.
        "testSource" | "searchSource" | "remoteCover" | "sourceLibraries" | "artistBio" | "pluginCatalog" => "sources",
        "mixes" | "waveform" => "discovery",
        "headphones" => "sound",
        "artPreview" | "exportPack" | "blob" | "lobby" => "home",
        "widgetCatalog" | "widgetManifest" => "widgets",
        "canvas" => "canvas",
        "tracks" | "albums" | "artists" | "album" | "artist" | "playlists" | "playlistSources" | "playlistArtwork"
        | "playlistItems" | "folder" | "search" | "recent" | "bookmarks" | "stats" | "cover" | "tracksByIds"
        | "sourceLikes" => "query",
        _ => panic!("nobody has decided who answers {query}"),
    }
}

#[test]
fn every_intent_and_query_has_an_owner() {
    let kit = Kit::new();
    let seen = Seen::<&'static str>::default();
    let engine = kit.engine(Owners(seen.clone()));
    // The contract keeps an example of every variant, also of those that will come later.
    let examples = include_str!("../../../au-contracts/tests/golden/engine.json");
    let examples: BTreeMap<String, Vec<Value>> = serde_json::from_str(examples).unwrap();
    let name = |example: &Value| example["kind"].as_str().unwrap().to_owned();

    let kinds: BTreeSet<String> = examples["Intent"].iter().map(name).collect();
    let listed: BTreeSet<String> = KINDS.iter().map(|(kind, _)| (*kind).to_owned()).collect();
    assert_eq!(kinds, listed);
    for (kind, of_type) in KINDS {
        for example in &examples[of_type] {
            let intent: Intent = serde_json::from_value(json!({ "kind": kind, "value": example })).unwrap();
            engine.dispatch(intent);
            kit.rt.run_until_idle();
            let variant = name(example);
            assert_eq!(read(&seen), [owner(kind, &variant)], "{kind} {variant}");
        }
    }

    for example in &examples["Query"] {
        let query: Query = serde_json::from_value(example.clone()).unwrap();
        assert!(kit.rt.block_on(engine.query(query)).is_err());
        let query = name(example);
        assert_eq!(read(&seen), [answerer(&query)], "{query}");
    }
    let by_rules = Query::Tracks {
        filter: TrackFilter::Rules(SmartRules {
            match_all: true,
            rules: Vec::new(),
            sort: TrackSort::default(),
            limit: None,
        }),
        sort: TrackSort::default(),
        offset: 0,
        limit: 50,
    };
    assert!(kit.rt.block_on(engine.query(by_rules)).is_err());
    assert_eq!(read(&seen), ["discovery"]);
    assert_eq!(
        at_once(engine.next_notice()),
        None,
        "whoever asked sees by itself that it failed"
    );
}

#[test]
fn controlled_device_gets_what_is_for_the_player() {
    let kit = Kit::new();
    let seen = Seen::<&'static str>::default();
    let engine = kit.engine(Owners(seen.clone()));
    let slices = engine.cx(Part::Connect).slices;
    let ask = || {
        engine.dispatch(toggle());
        engine.dispatch(no_loop());
        engine.dispatch(remove_bookmark(1));
        kit.rt.run_until_idle();
        let queue = Query::Queue {
            queue: None,
            offset: 0,
            limit: 50,
        };
        assert!(kit.rt.block_on(engine.query(queue)).is_err());
        let mut asked = read(&seen);
        asked.sort_unstable();
        asked
    };
    slices.connect.set(ConnectSlice {
        controlling: Some("phone".into()),
        ..ConnectSlice::default()
    });
    assert_eq!(ask(), ["connect", "connect", "connect", "library"]);
    slices.connect.update(|connect| connect.controlling = None);
    assert_eq!(ask(), ["library", "playback", "practice", "queue"]);
}

/// Needs a second for every answer.
struct Thinking(Seen<u64>);

impl Modules for Thinking {
    fn answer(&self, cx: EngineCx, _: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        let done = self.0.clone();
        Box::pin(async move {
            cx.rt.sleep_ms(1000).await;
            write(&done, cx.rt.mono_ms());
            Ok(QueryResult::Playlists(Vec::new()))
        })
    }
}

#[test]
fn dropped_question_stops_the_work() {
    let kit = Kit::new();
    let done = Seen::<u64>::default();
    let engine = kit.engine(Thinking(done.clone()));
    let (first, second) = (engine.query(Query::Playlists), engine.query(Query::Playlists));
    kit.rt.advance_ms(500);
    drop(first);
    assert_eq!(kit.rt.block_on(second), Ok(QueryResult::Playlists(Vec::new())));
    kit.rt.advance_ms(5000);
    assert_eq!(read(&done), [1000], "only the one somebody waited for");

    let late = engine.query(Query::Playlists);
    drop(engine);
    assert_eq!(kit.rt.block_on(late).unwrap_err().code, ErrorCode::Cancelled);
}
