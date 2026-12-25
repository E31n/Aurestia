//! Similar tracks.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::provider::{Capabilities, MediaProvider};
use au_net::http::Method;
use serde_json::json;

use crate::support::{Answer, Seen, TOKEN, fake_net, page, token_header, token_provider};

#[test]
fn similar_items() {
    let (rt, fake, net) = fake_net(|seen| match seen.path() {
        "/Items/track-1/Similar" => Answer::json(page(vec![
            json!({ "Id": "track-2" }),
            json!({ "Id": "track-3" }),
            json!({ "Id": "track-2" }),
            json!({ "Name": "without an id" }),
        ])),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    assert!(provider.capabilities().contains(Capabilities::SIMILAR));

    let rows = rt.block_on(provider.similar("track-1", 2)).expect("similar");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].item, "track-2");
    assert_eq!(rows[0].score, 0.0);
    assert_eq!(rows[1].item, "track-3");
    assert_eq!(rows[1].score, 0.0);
    let seen = fake.seen();
    let calls: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/Items/track-1/Similar")
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, Method::Get);
    assert_eq!(calls[0].query("userId").as_deref(), Some("user-1"));
    assert_eq!(calls[0].query("limit").as_deref(), Some("2"));
    let expected_auth = token_header(TOKEN);
    assert_eq!(calls[0].header("authorization"), Some(expected_auth.as_str()));

    let before = fake.seen().len();
    assert!(
        rt.block_on(provider.similar("track-1", 0))
            .expect("zero limit")
            .is_empty()
    );
    let error = rt.block_on(provider.similar("  ", 5)).expect_err("empty item");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(fake.seen().len(), before, "no request for an empty query");
}
