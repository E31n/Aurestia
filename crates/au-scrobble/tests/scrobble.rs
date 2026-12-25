//! Rules and signatures.
#![cfg(test)]

use std::collections::BTreeMap;

use au_scrobble::{ScrobbleRule, lastfm_signature};

#[test]
fn counts_at_half_or_four_minutes() {
    let four_minutes = ScrobbleRule::new(200_000);
    assert_eq!(four_minutes.needed_ms(), Some(100_000));
    assert!(!four_minutes.counts(99_999));
    assert!(four_minutes.counts(100_000));

    let long = ScrobbleRule::new(600_000);
    assert_eq!(long.needed_ms(), Some(240_000));
    assert!(!long.counts(239_999));
    assert!(long.counts(240_000));

    let too_short = ScrobbleRule::new(30_000);
    assert_eq!(too_short.needed_ms(), None);
    assert!(!too_short.counts(u32::MAX));
    let just_long_enough = ScrobbleRule::new(30_001);
    assert_eq!(just_long_enough.needed_ms(), Some(15_001));
    assert!(!just_long_enough.counts(15_000));
    assert!(just_long_enough.counts(15_001));
}

#[test]
fn lastfm_signature() {
    // The example in the Last.fm authentication specification, with the secret `ilovecher`.
    let params = BTreeMap::from([
        ("api_key".to_owned(), "xxxxxxxxxx".to_owned()),
        ("method".to_owned(), "auth.getSession".to_owned()),
        ("token".to_owned(), "yyyyyy".to_owned()),
    ]);
    assert_eq!(
        lastfm_signature(&params, "ilovecher"),
        "b87d61da3cda91a8b6746c4aef55d6f8"
    );

    // `format` and `callback` never go into the signature.
    let mut with_unsignable = params.clone();
    with_unsignable.insert("format".to_owned(), "json".to_owned());
    with_unsignable.insert("callback".to_owned(), "https://example.test/return".to_owned());
    assert_eq!(
        lastfm_signature(&with_unsignable, "ilovecher"),
        "b87d61da3cda91a8b6746c4aef55d6f8"
    );
}
