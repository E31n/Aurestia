//! The remaining cases of `plan/tools/songs.py`: numbering, renamed files, lookups and lyric conflicts.

use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

use au_contracts::ids::{SourceId, TrackId};
use au_store::db::Db;
use au_store::library::LibraryRepo;

use super::harness;
use super::songs_a::{DEFAULT_ARTISTS, renamed};

pub(super) async fn run(db: &Db, repo: &LibraryRepo, a: SourceId, b: SourceId) {
    let many_a = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "m1",
            "Many",
            "many|a",
            90_000,
            Some("Box"),
            Some(2),
            Some(3),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let many_b = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "m1",
            "Many",
            "many|a",
            90_000,
            Some("Box"),
            None,
            Some(15),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_eq!(many_a, many_b, "another numbering in another source: still one song");

    let u1 = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "u1",
            "Untitled",
            "untitled|a",
            4_000,
            Some("Loose"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let u2 = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "u2",
            "Untitled",
            "untitled|a",
            9_000,
            Some("Loose"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_ne!(u1, u2, "no numbers: they stay apart");
    let u3 = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "u3",
            "Untitled",
            "untitled|a",
            4_100,
            Some("Loose"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    assert!(u3 != u1 && u3 != u2, "no numbers: a third one joins neither");

    let mut reprise = Vec::new();
    for (source, item, number) in [
        (a, "p0", None),
        (a, "p1", Some(1)),
        (b, "p2", Some(2)),
        (a, "p2", Some(2)),
    ] {
        reprise.push(
            harness::upsert(
                db,
                repo,
                source,
                crate::song_args!(
                    item,
                    "Reprise",
                    "reprise|a",
                    50_000,
                    Some("Suite"),
                    Some(1),
                    number,
                    DEFAULT_ARTISTS,
                    &[],
                    None,
                    "flac",
                    "",
                    0
                ),
            )
            .await,
        );
    }
    let distinct: BTreeSet<TrackId> = [reprise[0], reprise[1], reprise[3]].into_iter().collect();
    assert_eq!(
        distinct.len(),
        3,
        "three times on an album, once without a number: that one is not mixed up with the others"
    );

    let skits = [
        (0usize, "a0", None::<u16>),
        (0, "a1", Some(1)),
        (1, "b1", Some(1)),
        (1, "b2", Some(2)),
    ];
    let mut apart = true;
    for order in harness::permutations(&skits) {
        let (db2, repo2) = harness::open().await;
        let ids = [
            harness::add_source(&db2, "0", "local").await,
            harness::add_source(&db2, "1", "local").await,
        ];
        let mut first = BTreeMap::new();
        for (source, item, number) in &order {
            let track = harness::upsert(
                &db2,
                &repo2,
                ids[*source],
                crate::song_args!(
                    *item,
                    "Skit",
                    "skit|a",
                    60_000,
                    Some("Album"),
                    Some(1),
                    *number,
                    DEFAULT_ARTISTS,
                    &[],
                    None,
                    "flac",
                    "",
                    0
                ),
            )
            .await;
            if let Entry::Vacant(place) = first.entry(track) {
                place.insert((ids[*source], *item));
                harness::like(&db2, track).await;
            }
        }
        // The song can have become another one meanwhile. What counts is where the file is now.
        let mut now = BTreeSet::new();
        for (source, item) in first.into_values() {
            now.insert(harness::track_of(&db2, source, item).await);
        }
        let liked: BTreeSet<TrackId> = harness::column_i64(&db2, "SELECT track_id FROM track_state", vec![])
            .await
            .into_iter()
            .map(TrackId)
            .collect();
        if liked != now {
            apart = false;
        }
    }
    assert!(
        apart,
        "one of them without a number: in every order a like stays with the one that was liked"
    );

    harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "o1",
            "Coda",
            "coda|a",
            50_000,
            Some("Suite"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::missing(repo, a, &["o1"], 30).await;
    harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "o2",
            "Coda",
            "coda|a",
            50_000,
            Some("Suite"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let o1_back = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "o1",
            "Coda",
            "coda|a",
            50_000,
            Some("Suite"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_ne!(
        o1_back,
        harness::track_of(db, a, "o2").await,
        "one of two without numbers was away while the other came: two songs, as in one scan"
    );

    for numbers in [(Some(1u16), Some(11u16)), (None, None)] {
        let (db2, repo2) = harness::open().await;
        let src = harness::add_source(&db2, "A", "local").await;
        let old = harness::upsert(
            &db2,
            &repo2,
            src,
            crate::song_args!(
                "first",
                "Intro",
                "intro|a",
                60_000,
                Some("Album"),
                Some(1),
                numbers.0,
                DEFAULT_ARTISTS,
                &[],
                None,
                "flac",
                "",
                1
            ),
        )
        .await;
        harness::like(&db2, old).await;
        harness::missing(&repo2, src, &["first"], 2).await;
        harness::upsert(
            &db2,
            &repo2,
            src,
            crate::song_args!(
                "later",
                "Intro",
                "intro|a",
                60_000,
                Some("Album"),
                Some(1),
                numbers.1,
                DEFAULT_ARTISTS,
                &[],
                None,
                "flac",
                "",
                3
            ),
        )
        .await;
        let back = harness::upsert(
            &db2,
            &repo2,
            src,
            crate::song_args!(
                "first",
                "Intro",
                "intro|a",
                60_000,
                Some("Album"),
                Some(1),
                numbers.0,
                DEFAULT_ARTISTS,
                &[],
                None,
                "flac",
                "",
                4
            ),
        )
        .await;
        let liked = harness::column_string(
            &db2,
            "SELECT item FROM track_versions v JOIN track_state s ON s.track_id = v.track_id WHERE s.liked",
            vec![],
        )
        .await;
        assert!(
            back == old && liked == vec!["first".to_owned()],
            "returning after a neighbour appeared at {numbers:?}: the oldest keeps the like"
        );
    }

    for ids in [false, true] {
        let (db2, repo2) = harness::open().await;
        let src = harness::add_source(&db2, "A", "local").await;
        let first = renamed(&db2, &repo2, src, ids, "Old", 1, 0).await;
        let last = renamed(&db2, &repo2, src, ids, "Old", 11, 0).await;
        harness::like(&db2, last).await;
        renamed(&db2, &repo2, src, ids, "New", 11, 1).await;
        renamed(&db2, &repo2, src, ids, "New", 1, 1).await;
        harness::missing(&repo2, src, &["Old/1", "Old/11"], 1).await;
        let seen = harness::pairs_i64(
            &db2,
            "SELECT track_no, track_id FROM track_versions WHERE missing_since IS NULL ORDER BY track_no",
            vec![],
        )
        .await;
        assert_eq!(
            seen,
            vec![(1, first.0), (11, last.0)],
            "renamed album and files in reverse order, recording ids {ids}: no swapped likes"
        );
    }

    let lookup = db
        .read(|conn| {
            let mut stmt =
                conn.prepare("EXPLAIN QUERY PLAN SELECT id FROM tracks WHERE match_key = ?1 OR mbid = ?2 OR id = ?3")?;
            let rows = stmt.query_map(rusqlite::params!["theme|a", "recording", Option::<i64>::None], |row| {
                row.get::<_, String>(3)
            })?;
            rows.collect::<rusqlite::Result<Vec<String>>>()
        })
        .await
        .unwrap();
    assert!(
        !lookup.iter().any(|line| line.contains("SCAN tracks")),
        "looking up a song by key or recording id does not scan the library"
    );

    let mut stay = true;
    for editions in [["Suite", "Suite Deluxe"], ["Suite Deluxe", "Suite"]] {
        let (db2, repo2) = harness::open().await;
        let ids = [
            harness::add_source(&db2, "0", "local").await,
            harness::add_source(&db2, "1", "local").await,
        ];
        let mut t = Vec::with_capacity(4);
        t.push(
            harness::upsert(
                &db2,
                &repo2,
                ids[0],
                crate::song_args!(
                    "d1",
                    "Ode",
                    "ode|a",
                    50_000,
                    Some("Suite"),
                    Some(1),
                    Some(5),
                    DEFAULT_ARTISTS,
                    &[],
                    None,
                    "flac",
                    "",
                    0
                ),
            )
            .await,
        );
        t.push(
            harness::upsert(
                &db2,
                &repo2,
                ids[0],
                crate::song_args!(
                    "d2",
                    "Ode",
                    "ode|a",
                    50_000,
                    Some("Suite"),
                    Some(1),
                    Some(6),
                    DEFAULT_ARTISTS,
                    &[],
                    None,
                    "flac",
                    "",
                    0
                ),
            )
            .await,
        );
        for edition in editions {
            t.push(
                harness::upsert(
                    &db2,
                    &repo2,
                    ids[1],
                    crate::song_args!(
                        edition,
                        "Ode (x)",
                        "ode x|a",
                        50_000,
                        Some(edition),
                        Some(1),
                        Some(5),
                        DEFAULT_ARTISTS,
                        &[],
                        Some("ode"),
                        "flac",
                        "",
                        0
                    ),
                )
                .await,
            );
        }
        harness::user_lyrics(&db2, t[0], "", "mine").await;
        harness::user_lyrics(&db2, t[2], "", "also mine").await;
        harness::upsert(
            &db2,
            &repo2,
            ids[0],
            crate::song_args!(
                "d1",
                "Ode",
                "ode|a",
                50_000,
                Some("Suite"),
                Some(1),
                Some(5),
                DEFAULT_ARTISTS,
                &[],
                Some("ode"),
                "flac",
                "",
                0
            ),
        )
        .await;
        let all = harness::column_i64(&db2, "SELECT track_id FROM track_versions ORDER BY id", vec![]).await;
        let expected: Vec<i64> = t.iter().map(|id| id.0).collect();
        if all != expected {
            stay = false;
        }
    }
    assert!(
        stay,
        "two texts the user wrote for one place: all files stay where they are"
    );

    let (db2, repo2) = harness::open().await;
    let ids = [
        harness::add_source(&db2, "0", "local").await,
        harness::add_source(&db2, "1", "local").await,
        harness::add_source(&db2, "2", "local").await,
        harness::add_source(&db2, "3", "local").await,
    ];
    let placed = [
        (1usize, "h", "x|a", Some("m"), "Album", 1u16),
        (1, "h2", "x|a", Some("m"), "Album", 2),
        (0, "r", "x|a", None, "Best", 2),
        (2, "a", "y|a", None, "Album", 1),
        (0, "s", "y|a", None, "Best", 1),
        (3, "c", "y|a", Some("m"), "Album", 1),
    ];
    for (source, item, key, mbid, album, number) in placed {
        harness::upsert(
            &db2,
            &repo2,
            ids[source],
            crate::song_args!(
                item,
                "X",
                key,
                50_000,
                Some(album),
                Some(1),
                Some(number),
                DEFAULT_ARTISTS,
                &[],
                mbid,
                "flac",
                "",
                0
            ),
        )
        .await;
    }
    let tracks: BTreeMap<String, TrackId> = {
        let rows: Vec<(String, i64)> = db2
            .read(|conn| {
                let mut stmt = conn.prepare("SELECT item, track_id FROM track_versions")?;
                let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap();
        rows.into_iter().map(|(item, id)| (item, TrackId(id))).collect()
    };
    let all = [tracks["h"], tracks["a"], tracks["c"], tracks["r"]];
    assert!(
        all.iter().all(|id| *id == tracks["h"]) && tracks.values().copied().collect::<BTreeSet<_>>().len() == 3,
        "a song that goes to its place leaves behind who would meet a neighbour there, also on another album"
    );
}
