//! Edits can arrive while a scan is waiting for the next batch.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::error::ErrorCode;
use au_contracts::provider::{Capabilities, MediaProvider, ScanSink, SyncCursor};
use au_contracts::rt::Runtime;
use au_testkit::{FakeProvider, FakeRuntime, FakeSink, library};

#[test]
fn a_write_during_a_scan_reaches_the_next_scan() {
    let rt = FakeRuntime::new();
    let original = library(99, 501);
    assert_eq!(library(99, 13), original[..13]);
    assert!(library(99, 0).is_empty());
    let source = Arc::new(FakeProvider::with(original.clone()).latency(rt.clone(), 20));
    let writer = source.clone();
    let change = rt.sleep_ms(30);
    let gone = original[500].item.clone();
    let _handle = rt.spawn(
        "edit",
        Box::pin(async move {
            change.await;
            writer.remove(&gone);
        }),
    );
    let mut sink = FakeSink::new();
    let cursor = rt.block_on(source.scan(None, &mut sink)).unwrap();
    assert_eq!(sink.batches()[1].upserts, original[500..]);
    assert_eq!(rt.block_on(sink.known()).unwrap().len(), 501);
    let next = rt.block_on(source.scan(Some(cursor), &mut sink)).unwrap();
    assert_eq!(sink.batches()[2].removed, [original[500].item.clone()]);
    assert_eq!(rt.block_on(sink.known()).unwrap().len(), 500);
    source.put(original[500].clone());
    rt.block_on(source.scan(Some(next), &mut sink)).unwrap();
    assert_eq!(sink.batches()[3].upserts, original[500..]);
    assert!(sink.batches()[3].removed.is_empty());
}

#[test]
fn a_bad_cursor_leaves_the_sink_untouched() {
    let rt = FakeRuntime::new();
    let source = FakeProvider::with(library(0, 1));
    let mut sink = FakeSink::new();
    for cursor in ["x", "2", "-1"] {
        let result = rt.block_on(source.scan(Some(SyncCursor(cursor.into())), &mut sink));
        assert_eq!(result.unwrap_err().code, ErrorCode::InvalidInput);
        assert!(sink.batches().is_empty());
    }
}

#[test]
fn mixed_batches_never_exceed_the_limit() {
    let rt = FakeRuntime::new();
    let tracks = library(2, 1004);
    let source = FakeProvider::with(tracks.clone()).capabilities(Capabilities::INDEXABLE | Capabilities::RATINGS);
    let cursor = rt.block_on(source.scan(None, &mut FakeSink::new())).unwrap();
    for (i, track) in tracks.iter().enumerate() {
        if i % 2 == 0 {
            source.remove(&track.item)
        } else {
            rt.block_on(source.set_rating(&track.item, Some(4))).unwrap();
        }
    }
    let mut sink = FakeSink::new();
    rt.block_on(source.scan(Some(cursor), &mut sink)).unwrap();
    assert_eq!(
        sink.batches()
            .iter()
            .map(|b| b.upserts.len() + b.removed.len())
            .collect::<Vec<_>>(),
        [500, 500, 4]
    );
    assert_eq!(sink.batches()[2].done, 1004);
    let mut full = FakeSink::new();
    rt.block_on(source.scan(None, &mut full)).unwrap();
    assert!(full.batches().iter().all(|b| b.removed.is_empty()));
    assert_eq!(rt.block_on(full.known()).unwrap().len(), 502);
}

#[test]
fn a_cancelled_empty_scan_does_not_advance_the_cursor() {
    let rt = FakeRuntime::new();
    let source = FakeProvider::with(vec![]);
    let mut sink = FakeSink::new().cancel_after(0);
    assert_eq!(
        rt.block_on(source.scan(None, &mut sink)).unwrap_err().code,
        ErrorCode::Cancelled
    );
    assert!(sink.batches().is_empty());
}

#[test]
fn a_cancelled_delta_does_not_remove_anything() {
    let rt = FakeRuntime::new();
    let original = library(33, 501);
    let source = FakeProvider::with(original.clone());
    let mut sink = FakeSink::new();
    let cursor = rt.block_on(source.scan(None, &mut sink)).unwrap();
    let mut sink = sink.cancel_after(3);
    for row in original {
        source.remove(&row.item);
    }
    let result = rt.block_on(source.scan(Some(cursor), &mut sink));
    assert_eq!(result.unwrap_err().code, ErrorCode::Cancelled);
    assert_eq!(rt.block_on(sink.known()).unwrap().len(), 501);
}
