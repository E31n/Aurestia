//! Second half of the cases of `plan/tools/songs.py`, on the same library as the first.

use std::collections::BTreeSet;

use au_contracts::ids::SourceId;
use au_store::db::Db;
use au_store::library::LibraryRepo;
use rusqlite::types::Value;

use super::harness;

pub(super) const DEFAULT_ARTISTS: &[(&str, &str)] = &[("A", "a")];

pub async fn run(db: &Db, repo: &LibraryRepo, a: SourceId, b: SourceId) {
    let x = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "x/l",
            "Single",
            "single|a",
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
    let y = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "y/l",
            "Single",
            "single|a",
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
    assert_eq!(x, y, "without an album two copies are one song");

    let w = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "w",
            "Waltz",
            "waltz|a",
            80_000,
            Some("Tape"),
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
    harness::like(db, w).await;
    let new_w = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "new/w",
            "Waltz",
            "waltz|a",
            80_000,
            Some("Tape"),
            None,
            None,
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            50
        ),
    )
    .await;
    harness::set_rating(db, new_w, Some(4)).await;
    harness::exec(
        db,
        "INSERT INTO bookmarks(track_id, start_ms, label, created_at) VALUES (?1, 1, 'here', 0)",
        vec![Value::Integer(new_w.0)],
    )
    .await;
    harness::missing(repo, a, &["w"], 50).await;
    harness::missing(repo, a, &["w"], 70).await;
    assert_eq!(
        harness::track_of(db, a, "new/w").await,
        w,
        "a renamed file without a number keeps its song"
    );
    assert_eq!(
        harness::scalar(db, "SELECT count(*) FROM tracks WHERE match_key = 'waltz|a'", vec![]).await,
        1,
        "a renamed file without a number leaves one song"
    );
    assert_eq!(
        harness::pairs_i64(
            db,
            "SELECT liked, rating FROM track_state WHERE track_id = ?1",
            vec![Value::Integer(w.0)],
        )
        .await,
        vec![(1, 4)],
        "and what the user did with it meanwhile"
    );
    assert_eq!(
        harness::scalar(db, "SELECT track_id FROM bookmarks", vec![]).await,
        w.0,
        "and the bookmark came along"
    );
    assert_eq!(
        harness::scalar(db, "SELECT missing_since FROM track_versions WHERE item = 'w'", vec![],).await,
        50,
        "missing since the first time, not the last"
    );

    let v = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "v",
            "Vals",
            "vals|a",
            80_000,
            Some("Tape"),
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
    for item in ["v1", "v2"] {
        harness::upsert(
            db,
            repo,
            a,
            crate::song_args!(
                item,
                "Vals",
                "vals|a",
                80_000,
                Some("Tape"),
                None,
                None,
                DEFAULT_ARTISTS,
                &[],
                None,
                "flac",
                "",
                60
            ),
        )
        .await;
    }
    harness::missing(repo, a, &["v"], 60).await;
    assert_eq!(
        harness::scalar(
            db,
            "SELECT count(*) FROM track_versions WHERE track_id = ?1",
            vec![Value::Integer(v.0)],
        )
        .await,
        1,
        "two new files for one that is gone: nobody guesses"
    );

    let main = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "s1",
            "Same",
            "same|a",
            100_000,
            Some("X"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("m"),
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "s2",
            "Same",
            "same|a",
            100_000,
            Some("Y"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("m"),
            "flac",
            "",
            0
        ),
    )
    .await;
    let s2_version = harness::version_of(db, b, "s2").await;
    let own = repo.split(s2_version).await.unwrap();
    assert_ne!(own, main, "split by hand: a song of its own");
    let c = harness::add_source(db, "C", "local").await;
    let c1 = harness::upsert(
        db,
        repo,
        c,
        crate::song_args!(
            "c1",
            "Same",
            "same|a",
            100_000,
            Some("Y"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("m"),
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_eq!(c1, main, "a third source joins the main one");
    harness::leave_item(db, repo, "s2").await;
    let s2_back = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "s2",
            "Same",
            "same|a",
            100_000,
            Some("Y"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("m"),
            "flac",
            "",
            0
        ),
    )
    .await;
    assert_eq!(s2_back, own, "gone, expired and back: still the split one");
    let media = au_store::media::MediaRepo::new(db.clone());
    let origin = au_contracts::lyrics::LyricsOrigin::Sidecar;
    media.save_lyrics_timing(own, "a".into(), 10, 2, 1).await.unwrap();
    media.save_lyrics_timing(own, "b".into(), 30, 3, 1).await.unwrap();
    media.save_lyrics_timing(main, "b".into(), 40, 4, 1).await.unwrap();
    assert!(harness::join(repo, main, own).await, "joining the split song works");
    assert_eq!(
        media.lyrics_timing(main, "a".into(), &origin, None).await.unwrap(),
        (10, 2)
    );
    assert_eq!(
        media.lyrics_timing(main, "b".into(), &origin, None).await.unwrap(),
        (40, 4)
    );
    harness::leave_item(db, repo, "s1").await;
    let joined_b = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "s2",
            "Same",
            "same|a",
            100_000,
            Some("Y"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            Some("m"),
            "flac",
            "",
            0
        ),
    )
    .await;
    let joined_a = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "s1",
            "Now Different",
            "different|a",
            170_000,
            Some("X"),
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
        BTreeSet::from([joined_b, joined_a]),
        BTreeSet::from([main]),
        "joined by hand: stays so after a scan, an absence and new tags"
    );

    let mut q = Vec::new();
    for item in ["q1", "q2", "q3", "q4"] {
        let key = format!("{item}|a");
        q.push(
            harness::upsert(
                db,
                repo,
                a,
                crate::song_args!(
                    item,
                    item,
                    key.as_str(),
                    100_000,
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
            .await,
        );
    }
    assert!(harness::join(repo, q[0], q[1]).await, "join q1 q2");
    assert!(harness::join(repo, q[2], q[3]).await, "join q3 q4");
    harness::leave_item(db, repo, "q4").await;
    assert!(harness::join(repo, q[0], q[2]).await, "join the two joined ones");
    let mut joined_all = BTreeSet::new();
    for item in ["q1", "q2", "q3", "q4"] {
        let key = format!("{item}|a");
        joined_all.insert(
            harness::upsert(
                db,
                repo,
                a,
                crate::song_args!(
                    item,
                    item,
                    key.as_str(),
                    100_000,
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
            .await,
        );
    }
    assert_eq!(
        joined_all,
        BTreeSet::from([q[0]]),
        "two joined ones joined again: also what is away just now"
    );

    let lx = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "x",
            "x",
            "x|a",
            100_000,
            Some("X"),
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
    let ly = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "y",
            "y",
            "y|a",
            100_000,
            Some("X"),
            Some(1),
            Some(8),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::user_lyrics(db, lx, "", "mine").await;
    harness::user_lyrics(db, ly, "", "also mine").await;
    assert!(
        !harness::join(repo, lx, ly).await
            && !harness::join(repo, lx, lx).await
            && harness::scalar(db, "SELECT count(*) FROM lyrics WHERE origin = 'user'", vec![]).await == 2,
        "two texts the user wrote: nothing is joined, nothing is lost"
    );

    let k = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "k1",
            "Old",
            "old|a",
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
    harness::like(db, k).await;
    let k_new = harness::upsert(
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
    assert_eq!(k_new, k, "new tags in a file keep its likes");
    assert_eq!(harness::shown(db, k).await.0, "New", "new tags show at once");
    let k1_version = harness::version_of(db, a, "k1").await;
    harness::download(db, k1_version, "done").await;
    harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "k2",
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
            80
        ),
    )
    .await;
    harness::missing(repo, a, &["k1"], 80).await;
    let k2_newer = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "k2",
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
    assert_eq!(k2_newer, k, "also when the file was renamed shortly before");
    assert_eq!(harness::shown(db, k).await.0, "Newer", "and shows its newest tags");

    super::songs_b_more::run(db, repo, a, b, k).await;
}
