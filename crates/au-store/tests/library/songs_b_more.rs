//! More cases of `plan/tools/songs.py`: renames with and without numbers, joins, and splits.

use std::collections::BTreeSet;

use au_contracts::ids::{SourceId, TrackId};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use rusqlite::types::Value;

use super::harness;
use super::songs_b::DEFAULT_ARTISTS;

pub(super) async fn run(db: &Db, repo: &LibraryRepo, a: SourceId, b: SourceId, k: TrackId) {
    let mut last = true;
    for left in [0usize, 1usize] {
        for first in [0usize, 1usize] {
            let (db2, repo2) = harness::open().await;
            let ids = [
                harness::add_source(&db2, "A", "local").await,
                harness::add_source(&db2, "B", "local").await,
            ];
            for source in ids {
                harness::upsert(
                    &db2,
                    &repo2,
                    source,
                    crate::song_args!(
                        "1",
                        "Old",
                        "old|a",
                        60_000,
                        None,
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
            }
            let t = harness::track_of(&db2, ids[0], "1").await;
            harness::missing(&repo2, ids[left], &["1"], 10).await;
            harness::upsert(
                &db2,
                &repo2,
                ids[1 - left],
                crate::song_args!(
                    "1",
                    "New",
                    "new|a",
                    60_000,
                    None,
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
            harness::missing(&repo2, ids[1 - left], &["1"], 20).await;
            let mut back = [TrackId(0), TrackId(0)];
            for f in [first, 1 - first] {
                let (title, key) = if f == left { ("Old", "old|a") } else { ("New", "new|a") };
                back[f] = harness::upsert(
                    &db2,
                    &repo2,
                    ids[f],
                    crate::song_args!(
                        "1",
                        title,
                        key,
                        60_000,
                        None,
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
            }
            if !(back[1 - left] == t && back[left] != t) {
                last = false;
            }
        }
    }
    assert!(
        last,
        "both were away: whoever comes back first, the song stays with the file it belonged to last"
    );

    let k1_again = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "k1",
            "New",
            "new|a",
            90_000,
            Some("K"),
            Some(1),
            Some(1),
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
        k1_again, k,
        "the old name turns up again with the old tags: a song of its own"
    );
    assert_eq!(
        harness::scalar(
            db,
            "SELECT count(*) FROM downloads JOIN track_versions v ON v.id = version_id WHERE v.item = 'k1'",
            vec![],
        )
        .await,
        1,
        "the old name's download is still there"
    );

    harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "k3",
            "Newer",
            "newer|a",
            90_000,
            Some("K"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "k2",
            "Best",
            "best|a",
            90_000,
            Some("K"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let best_b = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "k3",
            "Best",
            "best|a",
            90_000,
            Some("K"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_eq!(
        best_b, k,
        "a file and its copy on a server get new tags one after the other: still one song, still liked"
    );
    assert_eq!(
        harness::column_i64(
            db,
            "SELECT track_id FROM track_versions WHERE item IN ('k2', 'k3') ORDER BY id",
            vec![],
        )
        .await,
        vec![k.0, k.0],
        "both files are still on the liked song"
    );

    let h1 = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "h1",
            "Hana",
            "hana|a",
            90_000,
            Some("K"),
            Some(1),
            Some(5),
            DEFAULT_ARTISTS,
            &[],
            Some("hana"),
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::like(db, h1).await;
    harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "h2",
            "Hana",
            "hana|a",
            90_000,
            Some("K"),
            Some(1),
            Some(5),
            DEFAULT_ARTISTS,
            &[],
            None,
            "mp3",
            "",
            0
        ),
    )
    .await;
    let hanabi_a = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "h1",
            "Hanabi",
            "hanabi|a",
            90_000,
            Some("K"),
            Some(1),
            Some(5),
            DEFAULT_ARTISTS,
            &[],
            Some("hana"),
            "flac",
            "",
            0
        ),
    )
    .await;
    let hanabi_b = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "h2",
            "Hanabi",
            "hanabi|a",
            90_000,
            Some("K"),
            Some(1),
            Some(5),
            DEFAULT_ARTISTS,
            &[],
            None,
            "mp3",
            "",
            0
        ),
    )
    .await;
    assert_eq!(
        hanabi_a, hanabi_b,
        "the same when only the first of them has a MusicBrainz id"
    );
    assert_eq!(
        harness::scalar(
            db,
            "SELECT liked FROM track_state WHERE track_id = ?1",
            vec![Value::Integer(hanabi_a.0)],
        )
        .await,
        1,
        "and it is still liked"
    );

    let yuki_a = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "l1",
            "Yuki",
            "yuki|a",
            90_000,
            Some("L"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let yuki_b = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "l2",
            "Yuki",
            "yuki|a b",
            90_000,
            Some("L"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("yuki"),
            "flac",
            "",
            0
        ),
    )
    .await;
    let yuki_again = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "l1",
            "Yuki",
            "yuki|a",
            90_000,
            Some("L"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("yuki"),
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_ne!(
        yuki_a, yuki_b,
        "a MusicBrainz id that is added later brings two songs together"
    );
    assert_eq!(
        harness::column_i64(
            db,
            "SELECT DISTINCT track_id FROM track_versions WHERE item IN ('l1', 'l2')",
            vec![],
        )
        .await,
        vec![yuki_again.0],
        "both songs are one after the id is added"
    );

    let sora_a = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "o1",
            "Sora",
            "sora|a",
            90_000,
            None,
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            Some("sora"),
            "mp3",
            "",
            0
        ),
    )
    .await;
    let sora_b = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "o2",
            "Sora",
            "sora|a b",
            90_000,
            None,
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            Some("sora"),
            "mp3",
            "",
            0
        ),
    )
    .await;
    let sora_c = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "o3",
            "Sora",
            "sora|a",
            90_000,
            None,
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
    harness::missing(repo, b, &["o2"], 90).await;
    let sora_back = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "o2",
            "Sora",
            "sora|a b",
            90_000,
            None,
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            Some("sora"),
            "mp3",
            "",
            0
        ),
    )
    .await;
    assert_eq!(
        BTreeSet::from([sora_a, sora_b, sora_c, sora_back]),
        BTreeSet::from([sora_a]),
        "known by its id only, away and back: nothing changes, though the best file has no id"
    );

    let encore = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "07 Encore",
            "Encore",
            "encore|a",
            60_000,
            Some("Live"),
            Some(1),
            Some(7),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::like(db, encore).await;
    harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "09 Encore",
            "Encore",
            "encore|a",
            60_000,
            Some("Live"),
            Some(1),
            Some(9),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            95
        ),
    )
    .await;
    harness::missing(repo, a, &["07 Encore"], 95).await;
    assert_eq!(
        harness::track_of(db, a, "09 Encore").await,
        encore,
        "a tagger corrects the number and renames the file with it: still the same song"
    );
    let encore_mp3 = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "09 Encore.mp3",
            "Encore",
            "encore|a",
            60_000,
            Some("Live"),
            Some(1),
            Some(9),
            DEFAULT_ARTISTS,
            &[],
            None,
            "mp3",
            "",
            96
        ),
    )
    .await;
    assert_eq!(encore_mp3, encore, "a second format at the new number still joins");

    let d = harness::add_source(db, "D", "local").await;
    let zebra = harness::upsert(
        db,
        repo,
        d,
        crate::song_args!(
            "d1",
            "Zebra",
            "zebra|d",
            50_000,
            Some("Z"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    repo.remove_source(d).await.unwrap();
    assert!(
        harness::find(db, "zebra").await.is_empty(),
        "an untouched song goes, with its search row"
    );
    assert_eq!(
        harness::scalar(
            db,
            "SELECT count(*) FROM tracks WHERE id = ?1",
            vec![Value::Integer(zebra.0)]
        )
        .await,
        0,
        "an untouched song goes"
    );
    let e = harness::add_source(db, "E", "local").await;
    assert!(e.0 > d.0, "ids are never used twice (sources)");
    let other = harness::upsert(
        db,
        repo,
        e,
        crate::song_args!(
            "e1",
            "Other",
            "other|e",
            50_000,
            Some("Z"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    assert!(other.0 > zebra.0, "ids are never used twice (tracks)");
    let refused = db
        .write::<()>("test-late-play", move |tx| {
            tx.execute(
                "INSERT INTO plays(track_id, started_at, played_ms, completed, device) VALUES (?1, 0, 0, 1, 'pc')",
                [zebra.0],
            )?;
            Ok(())
        })
        .await
        .is_err();
    assert!(refused, "late history of a gone song is refused");
}
