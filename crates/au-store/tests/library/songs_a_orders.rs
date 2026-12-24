//! Order independence of songs on an album and connected through a third source.

use std::collections::BTreeMap;

use au_contracts::ids::{SourceId, TrackId};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use rusqlite::types::Value;

use super::harness;
use super::songs_a::DEFAULT_ARTISTS;

pub(super) async fn run(db: &Db, repo: &LibraryRepo, a: SourceId, b: SourceId) {
    let places_two = [1u16, 11u16];
    let places_three = [1u16, 11u16, 12u16];
    for (source_count, places) in [
        (2usize, &places_two[..]),
        (3usize, &places_two[..]),
        (2usize, &places_three[..]),
    ] {
        let mut pairs = Vec::new();
        for source in 0..source_count {
            for place in places {
                pairs.push((source, *place));
            }
        }
        let mut same_songs = true;
        let mut kept = true;
        for order in harness::permutations(&pairs) {
            let (db2, repo2) = harness::open().await;
            let mut ids = Vec::new();
            for source in 0..source_count {
                ids.push(harness::add_source(&db2, &source.to_string(), "local").await);
            }
            let mut started: BTreeMap<TrackId, (SourceId, String)> = BTreeMap::new();
            for (source, place) in &order {
                let item = place.to_string();
                let track = harness::upsert(
                    &db2,
                    &repo2,
                    ids[*source],
                    crate::song_args!(
                        item.as_str(),
                        "Interlude",
                        "inter|a",
                        60_000 + 300 * (*source as u32),
                        Some("Album"),
                        Some(1),
                        Some(*place),
                        DEFAULT_ARTISTS,
                        &[],
                        None,
                        "flac",
                        "",
                        0
                    ),
                )
                .await;
                if !started.contains_key(&track) {
                    started.insert(track, (ids[*source], item));
                    harness::like(&db2, track).await;
                }
            }
            for (track, (source, item)) in &started {
                if harness::track_of(&db2, *source, item).await != *track {
                    kept = false;
                }
            }
            let mut rows = harness::rows_string_i64(
                &db2,
                "SELECT group_concat(DISTINCT track_no), count(*) FROM track_versions GROUP BY track_id",
                vec![],
            )
            .await;
            rows.sort_by(|left, right| left.0.cmp(&right.0));
            let mut sorted_places = places.to_vec();
            sorted_places.sort_by_key(|place| place.to_string());
            let expected: Vec<(String, i64)> = sorted_places
                .into_iter()
                .map(|place| (place.to_string(), source_count as i64))
                .collect();
            if rows != expected {
                same_songs = false;
            }
        }
        assert!(
            same_songs,
            "{} times on an album in {} sources: the same songs in every order",
            places.len(),
            source_count
        );
        assert!(
            kept,
            "{} times on an album in {} sources: a like stays with the one that was liked",
            places.len(),
            source_count
        );
    }

    let connected = [
        (0usize, 1u16, "x|a", None::<&str>),
        (0, 11, "x|a", None),
        (1, 1, "y|a", Some("id")),
        (2, 1, "x|a", Some("id")),
    ];
    let mut same_songs = true;
    let mut kept = true;
    for order in harness::permutations(&connected) {
        let (db2, repo2) = harness::open().await;
        let mut ids = Vec::new();
        for source in 0..3 {
            ids.push(harness::add_source(&db2, &source.to_string(), "local").await);
        }
        for (source, place, key, mbid) in &order {
            let item = place.to_string();
            let track = harness::upsert(
                &db2,
                &repo2,
                ids[*source],
                crate::song_args!(
                    item.as_str(),
                    "X",
                    *key,
                    60_000,
                    Some("Album"),
                    Some(1),
                    Some(*place),
                    DEFAULT_ARTISTS,
                    &[],
                    *mbid,
                    "flac",
                    "",
                    0
                ),
            )
            .await;
            if *source == 1 {
                harness::like(&db2, track).await;
            }
        }
        let mut rows = harness::rows_string_i64(
            &db2,
            "SELECT group_concat(DISTINCT track_no), count(*) FROM track_versions GROUP BY track_id",
            vec![],
        )
        .await;
        rows.sort_by(|left, right| left.0.cmp(&right.0));
        if rows != vec![("1".to_owned(), 3), ("11".to_owned(), 1)] {
            same_songs = false;
        }
        let liked = harness::column_i64(
            &db2,
            "SELECT v.track_no FROM track_state s \
             JOIN track_versions v ON v.track_id = s.track_id AND v.source_id = ?1 WHERE s.liked",
            vec![Value::Integer(ids[0].0)],
        )
        .await;
        if liked != vec![1] {
            kept = false;
        }
    }
    assert!(
        same_songs,
        "connected only through a third source: one song in every order"
    );
    assert!(
        kept,
        "connected only through a third source: the like comes along"
    );
}
