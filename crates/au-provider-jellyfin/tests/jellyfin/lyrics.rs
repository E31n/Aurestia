//! Lyrics, including Jellyfin tick conversion and unsynced lyrics.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::lyrics::{LyricsFormat, LyricsLayer, SyncLevel};
use au_contracts::provider::{Capabilities, MediaProvider};
use au_net::http::Method;
use serde_json::json;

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

    let raws = rt.block_on(provider.lyrics("track-1")).expect("synced lyrics");
    assert_eq!(raws.len(), 1);
    assert_eq!(raws[0].format, LyricsFormat::Structured);
    assert_eq!(raws[0].layer, LyricsLayer::Main);
    assert!(raws[0].lang.is_none());
    let doc = au_lyrics::structured::from_structured(&raws).expect("parse synced lyrics");
    assert_eq!(doc.sync, SyncLevel::Line);
    assert_eq!(doc.lines.len(), 2);
    assert_eq!(doc.lines[0].start_ms, 1_500);
    assert_eq!(doc.lines[0].end_ms, 3_250);
    assert_eq!(doc.lines[0].text, "First made up line");
    assert_eq!(doc.lines[1].start_ms, 3_250);
    assert_eq!(doc.lines[1].end_ms, 13_250);

    let word_raws = rt.block_on(provider.lyrics("track-word")).expect("word lyrics");
    let word_doc = au_lyrics::structured::from_structured(&word_raws).expect("parse word lyrics");
    assert_eq!(word_doc.sync, SyncLevel::Word);
    assert_eq!(word_doc.lines.len(), 1);
    let line = &word_doc.lines[0];
    assert_eq!(line.start_ms, 2_000);
    assert_eq!(line.words.len(), 2);
    let ranges: Vec<(u32, u32)> = line.words.iter().map(|word| (word.from, word.to)).collect();
    assert_eq!(ranges, vec![(0, 5), (6, 10)]);
    let times: Vec<(u32, u32)> = line.words.iter().map(|word| (word.start_ms, word.end_ms)).collect();
    assert_eq!(times, vec![(2_000, 2_400), (2_400, 3_000)]);

    let plain = rt.block_on(provider.lyrics("track-plain")).expect("unsynced lyrics");
    let plain_doc = au_lyrics::structured::from_structured(&plain).expect("parse unsynced lyrics");
    assert_eq!(plain_doc.sync, SyncLevel::None);
    assert_eq!(plain_doc.lines.len(), 2);
    assert_eq!(plain_doc.lines[0].text, "Made up plain line one");
    assert_eq!(plain_doc.lines[0].start_ms, 0);
    assert_eq!(plain_doc.lines[0].end_ms, 0);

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
