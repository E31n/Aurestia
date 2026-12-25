//! Lyrics go to `au-lyrics` as the server sent them. The ticks and the unsynced form are tested there.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::lyrics::{LyricsFormat, LyricsLayer};
use au_contracts::provider::{Capabilities, MediaProvider};
use au_net::http::Method;
use serde_json::{Value, json};

use crate::support::{Answer, Seen, TOKEN, fake_net, token_header, token_provider};

#[test]
fn lyrics_ticks() {
    let synced = json!({
        "Metadata": { "IsSynced": true },
        "Lyrics": [
            { "Text": "First made up line", "Start": 1_500_i64 * 10_000 },
            { "Text": "Second made up line", "Start": 3_250_i64 * 10_000 },
        ],
    });
    let word_synced = json!({
        "Metadata": { "IsSynced": true },
        "Lyrics": [{
            "Text": "First made up line",
            "Start": 2_000_i64 * 10_000,
            "Cues": [
                { "Position": 0, "EndPosition": 5, "Start": 2_000_i64 * 10_000, "End": 2_400_i64 * 10_000 },
                { "Position": 6, "EndPosition": 10, "Start": 2_400_i64 * 10_000, "End": 3_000_i64 * 10_000 },
            ],
        }],
    });
    let unsynced = json!({
        "Lyrics": [
            { "Text": "Made up plain line one", "Start": null },
            { "Text": "Made up plain line two", "Start": null },
        ],
    });
    let sent = [
        ("track-1", synced.clone()),
        ("track-word", word_synced.clone()),
        ("track-plain", unsynced.clone()),
    ];
    let (rt, fake, net) = fake_net(move |seen| match seen.path() {
        "/Audio/track-1/Lyrics" => Answer::json(synced.clone()),
        "/Audio/track-word/Lyrics" => Answer::json(word_synced.clone()),
        "/Audio/track-plain/Lyrics" => Answer::json(unsynced.clone()),
        "/Audio/track-empty/Lyrics" => Answer::json(json!({ "Lyrics": [] })),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    assert!(
        provider
            .capabilities()
            .contains(Capabilities::LYRICS | Capabilities::WORD_LYRICS)
    );

    for (item, sent) in sent {
        let raws = rt.block_on(provider.lyrics(item)).expect(item);
        assert_eq!(raws.len(), 1);
        assert_eq!(raws[0].format, LyricsFormat::Structured);
        assert_eq!(raws[0].layer, LyricsLayer::Main);
        assert!(raws[0].lang.is_none());
        assert_eq!(serde_json::from_str::<Value>(&raws[0].body).expect("json"), sent);
    }

    assert!(
        rt.block_on(provider.lyrics("track-missing"))
            .expect("missing lyrics")
            .is_empty()
    );
    assert!(
        rt.block_on(provider.lyrics("track-empty"))
            .expect("empty lyrics")
            .is_empty()
    );
    let error = rt.block_on(provider.lyrics("  ")).expect_err("empty item");
    assert_eq!(error.code, au_contracts::error::ErrorCode::InvalidInput);

    let seen = fake.seen();
    let calls: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/Audio/track-1/Lyrics")
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].method, Method::Get);
    let expected_auth = token_header(TOKEN);
    assert_eq!(calls[0].header("authorization"), Some(expected_auth.as_str()));
}
