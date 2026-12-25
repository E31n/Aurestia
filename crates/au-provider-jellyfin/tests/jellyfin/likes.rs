//! Favourites both ways and the absence of star ratings.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::error::ErrorCode;
use au_contracts::provider::{Capabilities, MediaProvider};
use au_net::http::Method;
use serde_json::json;

use crate::support::{Answer, Seen, TOKEN, fake_net, token_header, token_provider};

#[test]
fn favourites_and_ratings() {
    let (rt, fake, net) = fake_net(|seen| match seen.path() {
        "/UserFavoriteItems/track-1" => {
            Answer::json(json!({ "IsFavorite": seen.method == Method::Post, "PlayCount": 0 }))
        }
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    let capabilities = provider.capabilities();
    assert!(capabilities.contains(Capabilities::LIKES));
    assert!(!capabilities.contains(Capabilities::RATINGS));

    rt.block_on(provider.set_liked("track-1", true)).expect("like");
    rt.block_on(provider.set_liked("track-1", false)).expect("unlike");
    let seen = fake.seen();
    let calls: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/UserFavoriteItems/track-1")
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].method, Method::Post);
    assert_eq!(calls[1].method, Method::Delete);
    let expected_auth = token_header(TOKEN);
    for call in calls {
        assert_eq!(call.query("userId").as_deref(), Some("user-1"));
        assert_eq!(call.header("authorization"), Some(expected_auth.as_str()));
    }

    let before = fake.seen().len();
    for rating in [Some(3), Some(0), None] {
        let error = rt
            .block_on(provider.set_rating("track-1", rating))
            .expect_err("Jellyfin has no star rating");
        assert_eq!(error.code, ErrorCode::Unsupported);
    }
    assert_eq!(fake.seen().len(), before, "ratings make no request");

    let error = rt.block_on(provider.set_liked("gone", true)).expect_err("missing item");
    assert_eq!(error.code, ErrorCode::NotFound);
    let error = rt.block_on(provider.set_liked("  ", true)).expect_err("empty item");
    assert_eq!(error.code, ErrorCode::InvalidInput);
}
