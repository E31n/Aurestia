#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::provider::{Capabilities, MediaProvider, SyncCursor};
use au_testkit::FakeSink;
use serde_json::{Value, json};

use super::{manifest, route, setup};

fn indexable() -> Value {
    let mut info = manifest(&[]);
    info["indexable"] = json!(true);
    info
}

#[tokio::test]
async fn scan_is_bounded_and_cancellable() {
    let tracks: Vec<_> = (0..501).map(|i| json!({"id":i.to_string(),"title":"Song"})).collect();
    let changes = json!({"upserts":tracks, "removed":["old"], "more":false, "cursor":"next"});
    let (server, plugin) = setup(indexable(), vec![route("/api/changes", changes)]).await;
    assert!(
        plugin
            .capabilities()
            .contains(Capabilities::INDEXABLE | Capabilities::CHANGE_FEED)
    );
    let mut sink = FakeSink::new();
    let cursor = plugin
        .scan(Some(SyncCursor("a&b".into())), &mut sink)
        .await
        .expect("scan");
    assert_eq!(cursor.0, "next");
    assert_eq!(server.requests()[1].target, "/api/changes?cursor=a%26b");
    assert_eq!(sink.batches().iter().map(|b| b.upserts.len()).sum::<usize>(), 501);
    assert!(sink.batches().iter().all(|b| b.upserts.len() + b.removed.len() <= 500));
    let last = sink.batches().last().expect("final batch");
    assert_eq!(last.removed, ["old"]);
    assert_eq!(last.total, Some(502));
    assert_eq!(last.done, 502);
    let mut stopped = FakeSink::new().cancel_after(1);
    assert_eq!(
        plugin.scan(None, &mut stopped).await.expect_err("cancel").code,
        ErrorCode::Cancelled
    );
    assert_eq!(stopped.batches().len(), 1);
    assert!(stopped.batches()[0].removed.is_empty());
}

#[tokio::test]
async fn stalled_feed_never_removes_anything() {
    let changes = json!({"upserts":[],"removed":["keep"],"more":true,"cursor":"stalled"});
    let (server, plugin) = setup(indexable(), vec![route("/api/changes", changes)]).await;
    let mut sink = FakeSink::new();
    assert_eq!(
        plugin.scan(None, &mut sink).await.expect_err("cursor repeated").code,
        ErrorCode::Corrupt
    );
    assert!(sink.batches().iter().all(|b| b.removed.is_empty()));
    assert_eq!(server.requests().len(), 3);
}
