//! The bridge behaves like the engine to every screen, and refuses anything that is not a message.
#![cfg(test)]

mod support;

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use au_contracts::engine::{
    EngineApi, FileInput, HomeIntent, Intent, LibrarySlice, PlaybackIntent, Query, QueryResult, SourceIntent,
    StatsRange, StatsReport, UiRequest,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::AlbumId;
use au_contracts::platform::Secret;
use au_contracts::widget::WidgetFrame;
use au_testkit::{FakeEngine, FakeRuntime};

use crate::support::{
    Harness, Rng, SampleSlices, WatchingEngine, capture, error_counter, lock, poll_once, sample_config, sample_frame,
    sample_notice, sample_request, sample_slices,
};

fn check_like_the_engine(screen: Arc<dyn EngineApi>, fake: &FakeEngine, rt: &FakeRuntime, mut pump: impl FnMut()) {
    let intents = vec![
        Intent::Playback(PlaybackIntent::Play),
        Intent::Playback(PlaybackIntent::Pause),
        Intent::Playback(PlaybackIntent::SetVolume { value: 0.25 }),
        Intent::Home(HomeIntent::ImportPack {
            file: FileInput::Bytes(vec![0, 1, 2, 255]),
        }),
        Intent::Playback(PlaybackIntent::Next),
    ];
    for intent in &intents {
        screen.dispatch(intent.clone());
    }
    pump();
    assert_eq!(fake.intents(), intents, "intents arrive once and in order");

    let samples: SampleSlices = sample_slices();
    samples.set(fake);
    pump();
    samples.assert_visible(screen.slices());

    let clock = screen.frame("clock");
    assert_eq!(&**clock.borrow(), &WidgetFrame::default());
    let first_frame = sample_frame(1, 20.0);
    fake.set_frame("clock", first_frame.clone());
    pump();
    assert_eq!(&**clock.borrow(), &first_frame);
    let second_frame = sample_frame(2, 40.0);
    fake.set_frame("clock", second_frame.clone());
    pump();
    assert_eq!(&**clock.borrow(), &second_frame);

    let first_notice = sample_notice("first");
    let second_notice = sample_notice("second");
    fake.notice(first_notice.clone());
    fake.notice(second_notice.clone());
    let first_request = UiRequest::Raise;
    let second_request = sample_request();
    fake.request(first_request.clone());
    fake.request(second_request.clone());
    pump();
    assert_eq!(rt.block_on(screen.next_notice()), first_notice);
    assert_eq!(rt.block_on(screen.next_notice()), second_notice);
    assert_eq!(rt.block_on(screen.next_request()), first_request);
    assert_eq!(rt.block_on(screen.next_request()), second_request);

    let stats_query = Query::Stats {
        range: StatsRange::Week,
    };
    let stats_answer = QueryResult::Stats(StatsReport {
        plays: 7,
        ..StatsReport::default()
    });
    fake.answer(stats_query.clone(), stats_answer.clone());
    let answer = screen.query(stats_query.clone());
    pump();
    assert_eq!(rt.block_on(answer), Ok(stats_answer));

    let bytes_query = Query::Blob {
        path: "covers/1".to_owned(),
    };
    let bytes_answer = QueryResult::Bytes(vec![0, 1, 2, 255]);
    fake.answer(bytes_query.clone(), bytes_answer.clone());
    let answer = screen.query(bytes_query.clone());
    pump();
    assert_eq!(rt.block_on(answer), Ok(bytes_answer));

    let failed_query = Query::Album { id: AlbumId(1) };
    let failure = CoreError::new(ErrorCode::NotFound, "no such album");
    fake.refuse(failed_query.clone(), failure.clone());
    let answer = screen.query(failed_query.clone());
    pump();
    assert_eq!(rt.block_on(answer), Err(failure));
    assert_eq!(fake.asked(), vec![stats_query, bytes_query, failed_query]);
}

#[test]
fn no_screen_can_tell() {
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let direct: Arc<dyn EngineApi> = fake.clone();
    check_like_the_engine(direct, &fake, &rt, || {});

    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let harness = Harness::new(fake.clone(), rt.clone());
    check_like_the_engine(harness.screen_api(), &fake, &rt, || harness.pump());
}

#[test]
fn only_the_newest_value_matters() {
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let harness = Harness::new(fake.clone(), rt);
    assert!(harness.take_down().is_empty());

    fake.set_library(LibrarySlice {
        revision: 1,
        tracks: 1,
        ..LibrarySlice::default()
    });
    harness.run();
    let first = harness.take_down();
    assert_eq!(first.len(), 1);

    // The page is busy and has not taken the first update. The engine goes on changing.
    for revision in 2..=1000 {
        fake.set_library(LibrarySlice {
            revision,
            tracks: 1,
            ..LibrarySlice::default()
        });
    }
    harness.run();
    assert!(
        harness.take_down().is_empty(),
        "a second message crosses before the first is taken"
    );

    harness.deliver_to_screen(&first);
    let acks = harness.take_up();
    assert_eq!(acks.len(), 1);
    harness.deliver_to_engine(&acks);
    harness.run();
    let second = harness.take_down();
    assert_eq!(second.len(), 1);

    harness.deliver_to_screen(&second);
    let acks = harness.take_up();
    harness.deliver_to_engine(&acks);
    harness.pump();
    assert_eq!(
        first.len() + second.len(),
        2,
        "a thousand updates must not become a thousand messages"
    );
    assert_eq!(harness.screen.slices().library.borrow().revision, 1000);
}

#[test]
fn only_watched_frames_cross() {
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let harness = Harness::new(fake.clone(), rt);
    let watched = harness.screen.frame("watched");
    harness.pump();
    assert!(harness.take_down().is_empty());

    fake.set_frame("other", sample_frame(1, 10.0));
    fake.set_frame("watched", sample_frame(2, 20.0));
    harness.run();
    let down = harness.take_down();
    assert_eq!(down.len(), 1, "only the watched frame crossed");
    harness.deliver_to_screen(&down);
    let acks = harness.take_up();
    assert_eq!(acks.len(), 1);
    harness.deliver_to_engine(&acks);
    harness.pump();
    assert_eq!(&**watched.borrow(), &sample_frame(2, 20.0));

    fake.set_frame("other", sample_frame(3, 30.0));
    harness.pump();
    assert!(harness.take_down().is_empty(), "an unwatched frame crossed later");

    // The tile goes. One more frame finds nobody, then none crosses until somebody looks again.
    drop(watched);
    fake.set_frame("watched", sample_frame(4, 40.0));
    harness.pump();
    fake.set_frame("watched", sample_frame(5, 50.0));
    harness.run();
    assert!(harness.take_down().is_empty(), "nobody looks at this tile any more");
    let again = harness.screen.frame("watched");
    harness.pump();
    assert_eq!(&**again.borrow(), &sample_frame(5, 50.0));
}

#[test]
fn dropped_query_is_cancelled() {
    let rt = FakeRuntime::new();
    let watching = Arc::new(WatchingEngine::new(FakeEngine::new()));
    let engine: Arc<dyn EngineApi> = watching.clone();
    let harness = Harness::new(engine, rt);

    let future = harness.screen.query(Query::Mixes);
    let up = harness.take_up();
    assert_eq!(up.len(), 1);
    harness.deliver_to_engine(&up);
    assert!(!watching.dropped.load(Ordering::SeqCst));

    drop(future);
    let up = harness.take_up();
    assert_eq!(up.len(), 1);
    harness.deliver_to_engine(&up);
    harness.run();
    assert!(
        watching.dropped.load(Ordering::SeqCst),
        "the engine's query future was not dropped"
    );
}

#[test]
fn requests_cross_once() {
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let harness = Harness::new(fake.clone(), rt.clone());

    let mut waiting = harness.screen.next_request();
    assert!(poll_once(&mut waiting).is_pending());
    let first = UiRequest::Raise;
    fake.request(first.clone());
    harness.pump();
    drop(waiting);

    assert_eq!(rt.block_on(harness.screen.next_request()), first);
    let second = sample_request();
    fake.request(second.clone());
    harness.pump();
    assert_eq!(rt.block_on(harness.screen.next_request()), second);

    let mut none = harness.screen.next_request();
    assert!(poll_once(&mut none).is_pending());
    drop(none);
}

#[test]
fn secrets_cross_but_stay_out_of_logs() {
    const PASSWORD: &str = "hunter2-demo-only";

    let (capture, logs) = capture();
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    tracing::subscriber::with_default(capture, || {
        let harness = Harness::new(fake.clone(), rt.clone());
        let config = sample_config();
        let add = Intent::Source(SourceIntent::Add {
            config: config.clone(),
            secret: Some(Secret::new(PASSWORD)),
        });
        harness.screen.dispatch(add.clone());

        let query = Query::TestSource {
            config,
            secret: Some(Secret::new(PASSWORD)),
        };
        fake.answer(query.clone(), QueryResult::Bytes(vec![9, 8, 7]));
        let answer = harness.screen.query(query.clone());
        harness.pump();
        assert_eq!(fake.intents(), vec![add]);
        assert_eq!(fake.asked(), vec![query]);
        assert_eq!(rt.block_on(answer), Ok(QueryResult::Bytes(vec![9, 8, 7])));
    });

    let logs = lock(&logs);
    assert!(!logs.is_empty(), "logging at its most detailed produced no lines");
    assert!(
        logs.iter().any(|line| line.contains("intent.source")),
        "the intent kind was not logged: {logs:?}"
    );
    assert!(
        logs.iter().all(|line| !line.contains(PASSWORD)),
        "the password appeared in the logs: {logs:?}"
    );
}

#[test]
fn unreadable_messages_do_not_echo_private_text() {
    let harness = Harness::new(FakeEngine::new(), FakeRuntime::new());
    let (capture, logs) = capture();
    let private = "private-message-text";
    let message = rmp_serde::to_vec_named(&private).unwrap();
    tracing::subscriber::with_default(capture, || {
        harness.receive_on_engine(&message);
        harness.screen.receive(&message);
    });
    let logs = lock(&logs);
    assert_eq!(logs.len(), 2);
    assert!(logs.iter().all(|line| !line.contains(private)));
}

#[test]
fn nonsense_is_refused() {
    const TOTAL: usize = 10_000;
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let (counter, errors, events) = error_counter();

    tracing::subscriber::with_default(counter, || {
        let harness = Harness::new(fake.clone(), rt.clone());
        harness
            .screen
            .dispatch(Intent::Playback(PlaybackIntent::SetVolume { value: 0.5 }));
        harness.screen.dispatch(Intent::Home(HomeIntent::ImportPack {
            file: FileInput::Bytes(vec![0, 1, 2, 3]),
        }));
        fake.notice(sample_notice("hello"));
        fake.request(sample_request());
        fake.set_frame("clock", sample_frame(1, 20.0));
        let _frame = harness.screen.frame("clock");
        fake.answer(Query::Mixes, QueryResult::Bytes(vec![0, 1, 2, 255]));
        let answer = harness.screen.query(Query::Mixes);
        harness.pump();
        assert!(rt.block_on(answer).is_ok());
        let cancelled = harness.screen.query(Query::Album { id: AlbumId(1) });
        drop(cancelled);
        harness.pump();

        let valid: Vec<Vec<u8>> = harness
            .recorded()
            .into_iter()
            .filter(|message| !message.is_empty())
            .collect();
        assert!(!valid.is_empty());
        errors.store(0, Ordering::Relaxed);
        events.store(0, Ordering::Relaxed);

        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for index in 0..TOTAL {
            let message = if index.is_multiple_of(2) {
                // One byte alone can be a whole message.
                let len = 2 + (rng.next() % 64) as usize;
                let mut bytes = Vec::with_capacity(len);
                for _ in 0..len {
                    bytes.push(rng.next() as u8);
                }
                bytes
            } else {
                let base = &valid[(rng.next() as usize) % valid.len()];
                let cut = if base.len() <= 1 {
                    0
                } else {
                    (rng.next() as usize) % base.len()
                };
                base[..cut].to_vec()
            };
            if (index / 2).is_multiple_of(2) {
                harness.screen.receive(&message);
            } else {
                harness.receive_on_engine(&message);
            }
        }

        assert_eq!(
            errors.load(Ordering::Relaxed),
            TOTAL,
            "every nonsense message must be logged as an error"
        );
        assert_eq!(events.load(Ordering::Relaxed), TOTAL);
    });
}

#[test]
fn the_engine_clock_crosses_in_the_first_message() {
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    fake.set_mono_ms(5_000_000);
    let harness = Harness::new(fake, rt.clone());
    assert_eq!(harness.screen.mono_ms(), 5_000_000);
    rt.advance_ms(250);
    assert_eq!(harness.screen.mono_ms(), 5_000_250);
}

#[test]
fn two_screens_get_unique_rising_seek_numbers_without_asking() {
    let rt = FakeRuntime::new();
    let fake = FakeEngine::new();
    let first = Harness::new(fake.clone(), rt.clone());
    let second = Harness::new(fake.clone(), rt);

    let mut seen = BTreeSet::new();
    let (mut last_first, mut last_second) = (0, 0);
    for _ in 0..900 {
        let a = first.screen.next_seek_sequence();
        let b = second.screen.next_seek_sequence();
        assert!(a > last_first && b > last_second);
        assert!(seen.insert(a));
        assert!(seen.insert(b));
        last_first = a;
        last_second = b;
    }

    // The first page asked for the next block once only a quarter of its block was left.
    first.pump();
    for _ in 0..200 {
        let next = first.screen.next_seek_sequence();
        assert!(next > last_first);
        assert!(seen.insert(next));
        last_first = next;
    }
    assert!(last_first > 1024, "the next reserved block did not arrive");
}
