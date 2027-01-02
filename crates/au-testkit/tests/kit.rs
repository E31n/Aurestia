//! The fakes keep the promises of the contract. Else tests that use them would prove nothing.
#![cfg(test)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use au_contracts::audio::{AudioBackend, AudioEvent, AudioEvents, PcmTap, PlayItem, PlayToken};
use au_contracts::engine::{
    EngineApi, Intent, Notice, NoticeLevel, PlayStatus, PlaybackIntent, PlaybackSlice, Query, QueryResult, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::library::{LikeHook, Readings, StateField};
use au_contracts::model::{ReplayGain, Trim};
use au_contracts::platform::{Files, Network, Platform, Secret, SecretStore};
use au_contracts::provider::{
    Capabilities, MediaProvider, Providers, RemoteTrack, ScanSink, StreamRequest, SyncCursor,
};
use au_contracts::rt::Runtime;
use au_contracts::widget::{Block, Node, WidgetFrame};
use au_testkit::{
    AudioCall, FakeAudio, FakeEars, FakeEngine, FakeFiles, FakeLikes, FakePlatform, FakeProvider, FakeProviders,
    FakeReadings, FakeRuntime, FakeSink, FakeTap, START, library,
};
use tokio::sync::oneshot;

#[test]
fn virtual_time() {
    let rt = FakeRuntime::new();
    let done = Arc::new(AtomicBool::new(false));
    let (inside, flag) = (rt.clone(), done.clone());
    let started = Instant::now();
    let _task = rt.spawn(
        "sleeper",
        Box::pin(async move {
            inside.sleep_ms(600_000).await;
            flag.store(true, Ordering::Relaxed);
        }),
    );
    rt.advance_ms(599_999);
    assert!(!done.load(Ordering::Relaxed));
    rt.advance_ms(1);
    assert!(done.load(Ordering::Relaxed));
    assert_eq!((rt.mono_ms(), rt.unix_ms()), (600_000, START + 600_000));
    assert!(started.elapsed().as_secs() < 1, "nobody really waited");
}

#[test]
fn everybody_wakes_at_the_right_time() {
    let rt = FakeRuntime::new();
    let seen = Arc::new(Mutex::new(Vec::new()));
    for ms in [30, 10, 20, 10] {
        let (inside, seen) = (rt.clone(), seen.clone());
        let nap = async move {
            inside.sleep_ms(ms).await;
            inside.sleep_ms(ms).await;
            seen.lock().unwrap().push((ms, inside.mono_ms()));
        };
        rt.spawn("nap", Box::pin(nap)).detach();
    }
    rt.advance_ms(1000);
    assert_eq!(*seen.lock().unwrap(), [(10, 20), (10, 20), (20, 40), (30, 60)]);
    assert!(rt.tasks().is_empty() && rt.mono_ms() == 1000);
}

#[test]
fn a_dropped_handle_stops_its_task() {
    let rt = FakeRuntime::new();
    let inside = rt.clone();
    let forever = |inside: Arc<FakeRuntime>| async move {
        loop {
            inside.sleep_ms(1).await;
        }
    };
    let kept = rt.spawn("kept", Box::pin(forever(inside.clone())));
    drop(rt.spawn("dropped", Box::pin(forever(inside.clone()))));
    rt.spawn("detached", Box::pin(forever(inside))).detach();
    rt.advance_ms(5);
    assert_eq!(rt.tasks(), ["kept", "detached"]);
    drop(kept);
    assert_eq!(rt.tasks(), ["detached"]);
}

#[test]
fn time_jumps_when_everybody_waits() {
    let rt = FakeRuntime::new();
    let (send, receive) = oneshot::channel();
    let inside = rt.clone();
    rt.spawn(
        "sender",
        Box::pin(async move {
            inside.sleep_ms(5000).await;
            let _ = send.send("there");
        }),
    )
    .detach();
    assert_eq!(rt.block_on(receive), Ok("there"));
    assert_eq!(rt.mono_ms(), 5000);
}

#[test]
#[should_panic(expected = "nothing will ever wake this test")]
fn a_test_that_hangs_says_so() {
    FakeRuntime::new().block_on(std::future::pending::<()>());
}

#[test]
fn library_is_deterministic() {
    let started = Instant::now();
    let tracks = library(7, 50_000);
    assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());
    assert_eq!(tracks.len(), 50_000);
    assert_eq!(library(7, 1000), library(7, 1000));
    assert_ne!(library(7, 1000), library(8, 1000));

    let share = |of: &dyn Fn(&RemoteTrack) -> bool| {
        100.0 * tracks.iter().filter(|track| of(track)).count() as f32 / tracks.len() as f32
    };
    let cjk = |text: &str| {
        text.chars()
            .any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{4e00}'..='\u{9fff}' | '\u{ac00}'..='\u{d7a3}'))
    };
    let compilations = share(&|t| t.compilation == Some(true));
    let asian = share(&|t| cjk(&t.title));
    let bare = share(&|t| t.album.is_none() && t.track_no.is_none());
    assert!((6.0..10.0).contains(&compilations), "{compilations} % on compilations");
    assert!((3.5..6.5).contains(&asian), "{asian} % in Japanese, Chinese or Korean");
    assert!((2.0..4.0).contains(&bare), "{bare} % without tags");

    let items: std::collections::BTreeSet<&str> = tracks.iter().map(|t| t.item.as_str()).collect();
    assert_eq!(items.len(), tracks.len(), "every item has a name of its own");
    assert!(tracks.iter().all(|t| !t.title.is_empty() && t.duration_ms > 0));

    // The songs of an album are numbered 1, 2, 3 … on every disc.
    let mut albums: BTreeMap<(&str, &str, u16), Vec<u16>> = BTreeMap::new();
    for t in &tracks {
        if let (Some(album), Some(artist), Some(no)) = (&t.album, &t.album_artist, t.track_no) {
            albums
                .entry((artist, album, t.disc_no.unwrap_or(1)))
                .or_default()
                .push(no);
        }
    }
    assert!(albums.len() > 3000, "{} albums", albums.len());
    for (album, mut numbers) in albums {
        numbers.sort_unstable();
        let expected: Vec<u16> = (1..=numbers.len() as u16).collect();
        assert_eq!(numbers, expected, "{album:?}");
    }
}

fn play_item(token: u64) -> PlayItem {
    let track = library(1, 1).remove(0);
    PlayItem {
        token: PlayToken(token),
        track: TrackId(token as i64),
        source: au_contracts::provider::StreamSource::File {
            path: "/data/a.flac".into(),
        },
        format: track.format,
        gain: ReplayGain::default(),
        trim: Trim::default(),
        duration_ms: 200_000,
        album: None,
        mix: None,
    }
}

#[test]
fn fake_audio_reports_loads() {
    let rt = FakeRuntime::new();
    let (audio, ears) = (FakeAudio::new(rt.clone()), FakeEars::new());
    audio.start(ears.clone());
    let item = play_item(3);
    audio.load(item.clone(), 0, true);
    audio.finish_current();
    let token = PlayToken(3);
    let (format, duration_ms) = (item.format, item.duration_ms);
    let loaded = AudioEvent::Loaded {
        token,
        format,
        duration_ms,
    };
    let ended = AudioEvent::Ended {
        token,
        heard_ms: 200_000,
    };
    assert_eq!(ears.take(), [loaded, AudioEvent::Started { token }, ended]);
    assert_eq!(
        audio.calls(),
        [AudioCall::Load {
            item,
            start_ms: 0,
            autoplay: true
        }]
    );
}

#[test]
fn the_preloaded_song_follows() {
    let rt = FakeRuntime::new();
    let (audio, ears) = (FakeAudio::new(rt.clone()), FakeEars::new());
    audio.start(ears.clone());
    audio.load(play_item(1), 0, true);
    audio.preload_next(Some(play_item(2)));
    rt.advance_ms(60_000);
    audio.seek(PlayToken(1), 150_000, 1);
    audio.seek(PlayToken(2), 0, 1); // another song
    rt.advance_ms(50_000);
    ears.take();
    audio.finish_current();
    let (from, to) = (PlayToken(1), PlayToken(2));
    let heard = "60 s, a jump, then the last 50 s";
    assert_eq!(
        ears.take(),
        [AudioEvent::Advanced {
            from,
            to,
            heard_ms: 110_000
        }],
        "{heard}"
    );
    audio.preload_next(None);
    audio.finish_current();
    assert_eq!(
        ears.take(),
        [AudioEvent::Ended {
            token: to,
            heard_ms: 200_000
        }]
    );
    audio.finish_current();
    assert_eq!(ears.take(), [], "nothing plays, so nothing ends");
}

#[test]
fn positions_know_their_seek() {
    let rt = FakeRuntime::new();
    let (audio, ears) = (FakeAudio::new(rt.clone()), FakeEars::new());
    audio.start(ears.clone());
    audio.load(play_item(1), 10_000, false);
    audio.play();
    rt.advance_ms(2000);
    audio.seek(PlayToken(1), 90_000, 4);
    audio.pause();
    rt.advance_ms(2000);
    let token = PlayToken(1);
    let events = ears.take();
    let position = |seq, ms, at_mono_ms, heard_ms| AudioEvent::Position {
        token,
        seq,
        ms,
        at_mono_ms,
        heard_ms,
    };
    assert_eq!(
        events[1..],
        [
            AudioEvent::Started { token },
            position(4, 90_000, 2000, 2000),
            AudioEvent::Paused { token },
        ]
    );
    audio.report_position();
    assert_eq!(ears.take(), [position(4, 90_000, 4000, 2000)], "time stood still");
}

#[test]
fn scan_walks_in_batches() {
    let rt = FakeRuntime::new();
    let provider = FakeProvider::with(library(3, 1200)).latency(rt.clone(), 40);
    let mut sink = FakeSink::new();
    let cursor = rt.block_on(provider.scan(None, &mut sink)).unwrap();
    assert_eq!(
        sink.batches().iter().map(|b| b.upserts.len()).collect::<Vec<_>>(),
        [500, 500, 200]
    );
    assert_eq!(
        sink.batches().last().map(|b| (b.done, b.total)),
        Some((1200, Some(1200)))
    );
    assert!(rt.mono_ms() >= 120, "every batch takes its time");

    let nothing_new = rt
        .block_on(provider.scan(Some(cursor.clone()), &mut FakeSink::new()))
        .unwrap();
    assert_eq!(nothing_new, cursor);
    let mut changed = provider.tracks().remove(5);
    changed.title = "A better title".into();
    provider.put(changed.clone());
    let gone = provider.tracks().remove(9).item;
    provider.remove(&gone);
    let mut sink = FakeSink::new();
    let next = rt.block_on(provider.scan(Some(cursor.clone()), &mut sink)).unwrap();
    assert_ne!(next, cursor);
    assert_eq!(
        sink.batches()
            .iter()
            .flat_map(|b| b.upserts.clone())
            .collect::<Vec<_>>(),
        [changed]
    );
    assert_eq!(
        sink.batches()
            .iter()
            .flat_map(|b| b.removed.clone())
            .collect::<Vec<_>>(),
        [gone]
    );

    let mut tired = FakeSink::new().cancel_after(1);
    let stopped = rt.block_on(provider.scan(None, &mut tired));
    assert_eq!(stopped.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(tired.batches().len(), 1);
}

#[test]
fn a_source_fails_when_told() {
    let rt = FakeRuntime::new();
    let provider = FakeProvider::with(library(3, 20)).capabilities(Capabilities::INDEXABLE | Capabilities::LIKES);
    let item = provider.tracks()[0].item.clone();
    let request = StreamRequest {
        max_kbps: None,
        accept: vec![],
        start_ms: 0,
    };
    provider.fail_next(CoreError::new(ErrorCode::Unauthorized, "the password has changed"));
    assert_eq!(
        rt.block_on(provider.resolve(&item, &request)).unwrap_err().code,
        ErrorCode::Unauthorized
    );
    assert!(rt.block_on(provider.resolve(&item, &request)).is_ok(), "only once");
    provider.go_offline(true);
    assert_eq!(
        rt.block_on(provider.set_liked(&item, true)).unwrap_err().code,
        ErrorCode::Offline
    );
    provider.go_offline(false);
    rt.block_on(provider.set_liked(&item, true)).unwrap();
    assert_eq!(provider.tracks()[0].liked, Some(true));
    assert_eq!(
        rt.block_on(provider.set_rating(&item, Some(3))).unwrap_err().code,
        ErrorCode::Unsupported
    );
    assert_eq!(
        rt.block_on(provider.resolve("nobody", &request)).unwrap_err().code,
        ErrorCode::NotFound
    );
    let expected = [
        format!("resolve {item}"),
        format!("resolve {item}"),
        format!("set_liked {item} true"),
        format!("set_liked {item} true"),
        format!("set_rating {item} Some(3)"),
        "resolve nobody".into(),
    ];
    assert_eq!(provider.calls(), expected, "also what failed");
}

#[test]
fn files_behave_like_a_disk() {
    let rt = FakeRuntime::new();
    let files = FakeFiles::new();
    let code = |result: Result<_, CoreError>| result.map(|_: ()| ()).unwrap_err().code;
    rt.block_on(files.write("/cache/covers/a.jpg", vec![1, 2, 3])).unwrap();
    assert_eq!(rt.block_on(files.append("/cache/covers/a.jpg", vec![4, 5])), Ok(5));
    assert_eq!(
        rt.block_on(files.append("/cache/new.part", vec![9])),
        Ok(1),
        "it starts a file"
    );
    assert_eq!(
        rt.block_on(files.read_at("/cache/covers/a.jpg", 3, 100)),
        Ok(vec![4, 5]),
        "what is there"
    );
    assert_eq!(rt.block_on(files.read_at("/cache/covers/a.jpg", 9, 100)), Ok(vec![]));

    let names = |folder: &str| -> Vec<(String, bool, u64)> {
        let list = rt.block_on(files.list(folder)).unwrap();
        list.into_iter().map(|f| (f.name, f.folder, f.bytes)).collect()
    };
    assert_eq!(
        names("/cache"),
        [("covers".into(), true, 0), ("new.part".into(), false, 1)]
    );
    rt.block_on(files.rename("/cache/new.part", "/cache/covers/b.jpg"))
        .unwrap();
    assert_eq!(names("/cache/covers").len(), 2);

    files.fill_up(true);
    assert_eq!(
        code(rt.block_on(files.write("/cache/covers/a.jpg", vec![0; 9]))),
        ErrorCode::StorageFull
    );
    assert_eq!(
        rt.block_on(files.read("/cache/covers/a.jpg")),
        Ok(vec![1, 2, 3, 4, 5]),
        "the old one stays whole"
    );
    files.fill_up(false);

    rt.block_on(files.remove("/cache/covers")).unwrap();
    assert_eq!(
        rt.block_on(files.read("/cache/covers/b.jpg")).unwrap_err().code,
        ErrorCode::NotFound
    );
    for path in ["/etc/passwd", "/cache/../etc/passwd", "relative"] {
        assert_eq!(
            code(rt.block_on(files.write(path, vec![]))),
            ErrorCode::NotFound,
            "{path} is outside"
        );
    }
}

#[test]
fn fake_engine_plays_its_part() {
    let rt = FakeRuntime::new();
    let engine = FakeEngine::new();
    let mut playback = engine.slices().playback.clone();
    engine.set_playback(PlaybackSlice {
        status: PlayStatus::Playing,
        ..PlaybackSlice::default()
    });
    assert!(playback.has_changed().unwrap());
    assert_eq!(playback.borrow_and_update().status, PlayStatus::Playing);

    engine.dispatch(Intent::Playback(PlaybackIntent::Next));
    assert_eq!(engine.intents(), [Intent::Playback(PlaybackIntent::Next)]);

    let empty = engine.frame("tile-1").borrow().clone();
    assert_eq!((empty.revision, &empty.root.block), (0, &Block::Space));
    let watcher = engine.frame("tile-1");
    engine.set_frame(
        "tile-1",
        WidgetFrame {
            root: Node::default(),
            revision: 4,
        },
    );
    assert_eq!(watcher.borrow().revision, 4);

    engine.answer(Query::Playlists, QueryResult::Playlists(vec![]));
    engine.refuse(Query::Mixes, CoreError::new(ErrorCode::Offline, "no network"));
    assert_eq!(
        rt.block_on(engine.query(Query::Playlists)),
        Ok(QueryResult::Playlists(vec![]))
    );
    assert_eq!(
        rt.block_on(engine.query(Query::Playlists)),
        Ok(QueryResult::Playlists(vec![])),
        "as often as asked"
    );
    assert_eq!(
        rt.block_on(engine.query(Query::Mixes)).unwrap_err().code,
        ErrorCode::Offline
    );
    assert_eq!(
        rt.block_on(engine.query(Query::WidgetCatalog)).unwrap_err().code,
        ErrorCode::Unsupported
    );
    assert_eq!(engine.asked().len(), 4);

    let notice = |key: &str| Notice {
        level: NoticeLevel::Info,
        key: key.into(),
        args: BTreeMap::new(),
        action: None,
    };
    engine.notice(notice("one"));
    drop(engine.next_notice());
    engine.notice(notice("two"));
    let keys = [
        rt.block_on(engine.next_notice()).key,
        rt.block_on(engine.next_notice()).key,
    ];
    assert_eq!(keys, ["one", "two"], "each once, and a dropped future loses nothing");
    engine.request(UiRequest::Raise);
    assert_eq!(rt.block_on(engine.next_request()), UiRequest::Raise);
}

#[test]
fn fake_platform_can_change_its_mind() {
    let rt = FakeRuntime::new();
    let platform = FakePlatform::new();
    let network = platform.network();
    assert_eq!(*network.borrow(), Network::Unmetered);
    platform.set_network(Network::Offline);
    assert_eq!(*network.borrow(), Network::Offline);
    platform.choose("C:/Users/x/lobby.zip", vec![7; 100]);
    assert_eq!(
        rt.block_on(platform.read_chosen("C:/Users/x/lobby.zip", 100)),
        Ok(vec![7; 100])
    );
    let too_large = rt.block_on(platform.read_chosen("C:/Users/x/lobby.zip", 99));
    assert_eq!(too_large.unwrap_err().code, ErrorCode::InvalidInput);
    assert_eq!(
        rt.block_on(platform.read_chosen("other", 9)).unwrap_err().code,
        ErrorCode::NotFound
    );

    let secrets = platform.secrets();
    rt.block_on(secrets.set("source:1", &Secret::new("hunter2"))).unwrap();
    assert_eq!(
        rt.block_on(platform.secrets().get("source:1")),
        Ok(Some(Secret::new("hunter2")))
    );
    rt.block_on(secrets.delete("source:1")).unwrap();
    assert_eq!(rt.block_on(secrets.get("source:1")), Ok(None));
}

/// Every trait of the contract has a fake, and each fits where the real one goes.
#[test]
fn every_trait_has_a_fake() {
    let rt: Arc<dyn Runtime> = FakeRuntime::new();
    let source: Arc<dyn MediaProvider> = Arc::new(FakeProvider::with(vec![]));
    let providers: Arc<dyn Providers> = Arc::new(FakeProviders::new(vec![source.clone()]));
    assert!(providers.get(source.source()).is_some() && providers.get(SourceId(99)).is_none());
    let _: Arc<dyn AudioBackend> = FakeAudio::new(rt.clone());
    let _: Arc<dyn AudioEvents> = FakeEars::new();
    let _: Arc<dyn EngineApi> = FakeEngine::new();
    let platform: Arc<dyn Platform> = FakePlatform::new();
    let _: Arc<dyn SecretStore> = platform.secrets();
    let _: Arc<dyn Files> = FakeFiles::new();
    let _: Box<dyn ScanSink> = Box::new(FakeSink::new());

    let tap: Arc<dyn PcmTap> = FakeTap::playing(vec![0.5; 64], 48_000);
    let mut out = [0.0; 100];
    let info = tap.latest(&mut out);
    assert_eq!(
        (info.written, info.sample_rate_hz, info.playing, out[63], out[64]),
        (64, 48_000, true, 0.5, 0.0)
    );

    let likes = FakeLikes::new();
    let hook: Arc<dyn LikeHook> = likes.clone();
    let rt = FakeRuntime::new();
    assert_eq!(
        rt.block_on(hook.outgoing(TrackId(1), StateField::Liked { on: true }))
            .unwrap(),
        []
    );
    assert_eq!(
        rt.block_on(hook.scanned(SourceId(1), vec!["a".into()], START)),
        Ok(true)
    );
    assert_eq!(likes.calls().len(), 2);

    let readings: Arc<dyn Readings> = Arc::new(FakeReadings::of([("夜", "yoru")]));
    assert_eq!(
        (readings.for_search("夜"), readings.for_search("plain")),
        ("yoru".into(), "plain".into())
    );
    let _ = SyncCursor(String::new());
}

#[test]
fn two_windows_can_seek_without_waiting_for_the_clock() {
    let window_a = FakeEngine::new();
    let window_b = window_a.clone();
    assert_eq!(window_a.mono_ms(), window_b.mono_ms());
    let first = window_a.next_seek_sequence();
    let second = window_b.next_seek_sequence();
    assert!(first > 0 && second > first);
}

#[test]
fn a_lookup_error_is_different_from_no_recipients() {
    let runtime = FakeRuntime::new();
    let hook = FakeLikes::new();
    hook.fail_next_outgoing(CoreError::new(ErrorCode::Internal, "lookup failed"));
    let outgoing = || hook.outgoing(TrackId(7), StateField::Liked { on: true });
    assert_eq!(runtime.block_on(outgoing()).unwrap_err().code, ErrorCode::Internal);
    assert_eq!(runtime.block_on(outgoing()).unwrap(), []);
}

/// Tokio makes a task yield after 128 steps. Inside the fake runtime nobody could wake it again.
#[tokio::test]
async fn a_long_way_inside_a_tokio_test_reaches_its_end() {
    let runtime = FakeRuntime::new();
    let steps = || async {
        for step in 0..1_000 {
            let (send, receive) = oneshot::channel();
            send.send(step).unwrap();
            assert_eq!(receive.await, Ok(step));
        }
    };
    runtime.block_on(steps());
    let done = Arc::new(AtomicBool::new(false));
    let seen = done.clone();
    let task = async move {
        steps().await;
        seen.store(true, Ordering::SeqCst);
    };
    runtime.spawn("long", Box::pin(task)).detach();
    runtime.run_until_idle();
    assert!(done.load(Ordering::SeqCst));
}
