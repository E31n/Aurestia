//! Playback sessions and the single call that counts a play.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::provider::{Capabilities, MediaProvider, PlaybackReport, ReportState};
use au_net::http::Method;
use serde_json::json;

use crate::support::{Answer, Seen, TOKEN, fake_net, token_header, token_provider};

const START_MS: i64 = 1_767_225_600_000;

#[test]
fn playback_session() {
    let (rt, fake, net) = fake_net(|seen| match (seen.method, seen.path()) {
        (Method::Post, "/Sessions/Playing/Progress") | (Method::Post, "/Sessions/Playing/Stopped") => {
            Answer::status(204, Vec::new())
        }
        (Method::Post, "/UserPlayedItems/track-1") => Answer::json(json!({ "PlayCount": 1 })),
        _ => Answer::status(404, Vec::new()),
    });
    let provider = token_provider(net, rt.clone());
    assert!(provider.capabilities().contains(Capabilities::REPORT));
    let report = |state: ReportState, position_ms: u32| PlaybackReport {
        item: "track-1".into(),
        state,
        position_ms,
        started_at: START_MS,
        rate: 1.0,
    };

    rt.block_on(provider.report(&report(ReportState::Started, 0)))
        .expect("start");
    for position in [10_000, 20_000, 30_000] {
        rt.block_on(provider.report(&report(ReportState::Progress, position)))
            .expect("progress");
    }
    rt.block_on(provider.report(&report(ReportState::Paused, 35_000)))
        .expect("pause");
    rt.block_on(provider.report(&report(ReportState::Stopped, 36_000)))
        .expect("stop");
    rt.block_on(provider.report(&report(ReportState::Scrobble, 36_000)))
        .expect("scrobble");

    let seen = fake.seen();
    assert!(
        seen.iter().all(|request| request.path() != "/Sessions/Playing"),
        "/Sessions/Playing raises PlayCount, so start is reported as progress"
    );
    let expected_auth = token_header(TOKEN);
    let progress: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/Sessions/Playing/Progress")
        .collect();
    assert_eq!(progress.len(), 5, "start, three progress ticks and pause");
    let expected_positions = [0_i64, 100_000_000, 200_000_000, 300_000_000, 350_000_000];
    let expected_paused = [false, false, false, false, true];
    let mut session_id: Option<String> = None;
    for (index, call) in progress.iter().enumerate() {
        assert_eq!(call.method, Method::Post);
        assert_eq!(call.header("authorization"), Some(expected_auth.as_str()));
        let body = call.json_body();
        assert_eq!(body["ItemId"].as_str(), Some("track-1"));
        assert_eq!(body["PositionTicks"].as_i64(), Some(expected_positions[index]));
        assert_eq!(body["IsPaused"].as_bool(), Some(expected_paused[index]));
        assert_eq!(body["PlayMethod"].as_str(), Some("DirectPlay"));
        let id = body["PlaySessionId"].as_str().expect("play session id").to_owned();
        assert!(!id.is_empty());
        if session_id.is_none() {
            session_id = Some(id);
        } else {
            assert_eq!(
                session_id.as_deref(),
                Some(id.as_str()),
                "the same PlaySessionId from start on"
            );
        }
    }

    let stopped: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/Sessions/Playing/Stopped")
        .collect();
    assert_eq!(stopped.len(), 1);
    assert_eq!(stopped[0].method, Method::Post);
    assert_eq!(stopped[0].header("authorization"), Some(expected_auth.as_str()));
    let stop = stopped[0].json_body();
    assert_eq!(stop["ItemId"].as_str(), Some("track-1"));
    assert_eq!(stop["PlaySessionId"].as_str(), session_id.as_deref());
    assert_eq!(stop["PositionTicks"].as_i64(), Some(360_000_000));

    let played: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/UserPlayedItems/track-1")
        .collect();
    assert_eq!(played.len(), 1, "one listen counts once");
    let scrobble = played[0];
    assert_eq!(scrobble.method, Method::Post);
    assert_eq!(scrobble.query("userId").as_deref(), Some("user-1"));
    assert_eq!(scrobble.query("datePlayed").as_deref(), Some("2026-01-01T00:00:00Z"));
    assert_eq!(scrobble.header("authorization"), Some(expected_auth.as_str()));

    let offline = PlaybackReport {
        item: "track-1".into(),
        state: ReportState::Scrobble,
        position_ms: 0,
        started_at: START_MS - 86_400_000,
        rate: 1.0,
    };
    rt.block_on(provider.report(&offline)).expect("offline scrobble");
    let seen = fake.seen();
    assert_eq!(
        seen.iter()
            .filter(|request| request.path() == "/Sessions/Playing/Progress")
            .count(),
        5,
        "a scrobble is no session state"
    );
    let played: Vec<&Seen> = seen
        .iter()
        .filter(|request| request.path() == "/UserPlayedItems/track-1")
        .collect();
    assert_eq!(played.len(), 2);
    assert_eq!(
        played[1].query("datePlayed").as_deref(),
        Some("2025-12-31T00:00:00Z"),
        "a later report of an offline play still counts"
    );
}
