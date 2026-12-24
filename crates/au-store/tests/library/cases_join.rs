//! Joining and splitting songs, with what the user did on both.

use au_contracts::error::ErrorCode;
use au_contracts::ids::TrackId;
use au_contracts::lyrics::{LyricsFormat, LyricsOrigin};
use au_store::media::{MediaRepo, StoredLyrics, WordLine};
use au_store::search::SearchRepo;
use rusqlite::types::Value;

use super::harness;

pub async fn join_and_split() {
    let (db, repo) = harness::open().await;
    let local = harness::add_source(&db, "Local", "local").await;
    let server = harness::add_source(&db, "Server", "subsonic").await;
    let other = harness::add_source(&db, "Other", "subsonic").await;
    let keep = harness::upsert(
        &db,
        &repo,
        local,
        crate::song_args!(
            "a1",
            "Keep",
            "keep|a",
            100_000,
            Some("Keep"),
            Some(1),
            Some(1),
            &[("Artist", "artist")],
            &["Pop"],
            None,
            "flac",
            "",
            10
        ),
    )
    .await;
    let merge = harness::upsert(
        &db,
        &repo,
        server,
        crate::song_args!(
            "b1",
            "Merge",
            "merge|b",
            100_000,
            Some("Merge"),
            Some(1),
            Some(1),
            &[("Artist", "artist")],
            &["Rock"],
            None,
            "mp3",
            "",
            10
        ),
    )
    .await;
    let merged_again = harness::upsert(
        &db,
        &repo,
        other,
        crate::song_args!(
            "c1",
            "Merge",
            "merge|b",
            100_000,
            Some("Merge"),
            Some(1),
            Some(1),
            &[("Artist", "artist")],
            &["Rock"],
            None,
            "mp3",
            "",
            10
        ),
    )
    .await;
    assert_eq!(merge, merged_again);
    assert_ne!(keep, merge);
    let version_a = harness::version_of(&db, local, "a1").await;
    let version_b = harness::version_of(&db, server, "b1").await;
    let version_c = harness::version_of(&db, other, "c1").await;
    harness::download(&db, version_a, "queued").await;
    harness::download(&db, version_b, "queued").await;
    harness::download(&db, version_c, "done").await;
    harness::exec(
        &db,
        "INSERT INTO track_state(track_id, liked, liked_at, rating, play_count, skip_count, last_played_at) \
         VALUES (?1, 0, NULL, 3, 5, 1, 1000)",
        vec![Value::Integer(keep.0)],
    )
    .await;
    harness::exec(
        &db,
        "INSERT INTO track_state(track_id, liked, liked_at, rating, play_count, skip_count, last_played_at) \
         VALUES (?1, 1, 500, 5, 7, 2, 2000)",
        vec![Value::Integer(merge.0)],
    )
    .await;
    harness::exec(
        &db,
        "UPDATE tracks SET trim_start_ms = 100, trim_end_ms = 5000 WHERE id = ?1",
        vec![Value::Integer(merge.0)],
    )
    .await;
    for track in [keep, merge] {
        harness::exec(
            &db,
            "INSERT INTO plays(track_id, started_at, played_ms, completed, device) VALUES (?1, 1000, 1000, 1, 'test')",
            vec![Value::Integer(track.0)],
        )
        .await;
        harness::exec(
            &db,
            "INSERT INTO bookmarks(track_id, start_ms, label, created_at) VALUES (?1, 1000, 'mark', 0)",
            vec![Value::Integer(track.0)],
        )
        .await;
    }
    harness::user_lyrics(&db, keep, "en", "mine").await;
    harness::user_lyrics(&db, merge, "ja", "kimi").await;
    let playlist = harness::insert_id(
        &db,
        "INSERT INTO playlists(name, kind, updated_at) VALUES ('P', 'manual', 0)",
        vec![],
    )
    .await;
    for (rank, track) in [("a", keep), ("b", merge)] {
        harness::exec(
            &db,
            "INSERT INTO playlist_items(playlist_id, rank, track_id, added_at) VALUES (?1, ?2, ?3, 0)",
            vec![
                Value::Integer(playlist),
                Value::Text(rank.to_owned()),
                Value::Integer(track.0),
            ],
        )
        .await;
    }
    let queue = harness::insert_id(
        &db,
        "INSERT INTO queues(name, icon, sort, updated_at) VALUES ('Q', 'q', 0, 0)",
        vec![],
    )
    .await;
    for (ordinal, track) in [(0i64, keep), (1, merge)] {
        harness::exec(
            &db,
            "INSERT INTO queue_items(queue_id, ordinal, base_order, play_order, track_id, origin) \
             VALUES (?1, ?2, ?2, ?2, ?3, 'context')",
            vec![Value::Integer(queue), Value::Integer(ordinal), Value::Integer(track.0)],
        )
        .await;
    }
    repo.join(keep, merge).await.unwrap();
    assert_eq!(
        repo.track(merge).await.unwrap_err().code,
        ErrorCode::NotFound,
        "the merged song is gone"
    );
    let joined = repo.track(keep).await.unwrap();
    assert_eq!(joined.versions.len(), 3, "all versions are on the kept song");
    assert!(joined.state.liked);
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT liked_at FROM track_state WHERE track_id = ?1",
            vec![Value::Integer(keep.0)]
        )
        .await,
        500
    );
    assert_eq!(joined.state.rating, Some(3), "the rating of the song that stays");
    assert_eq!(joined.state.play_count, 12, "plays added up");
    assert_eq!(joined.state.skip_count, 3, "skips added up");
    assert_eq!(joined.state.last_played_at, Some(2000));
    assert_eq!(joined.state.added_at, 10);
    assert_eq!(
        joined.trim.start_ms, 100,
        "trim of the other when the kept one has none"
    );
    assert_eq!(joined.trim.end_ms, Some(5000));
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM plays WHERE track_id = ?1",
            vec![Value::Integer(keep.0)]
        )
        .await,
        2
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM bookmarks WHERE track_id = ?1",
            vec![Value::Integer(keep.0)],
        )
        .await,
        2
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM playlist_items WHERE track_id = ?1",
            vec![Value::Integer(keep.0)],
        )
        .await,
        2
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM queue_items WHERE track_id = ?1",
            vec![Value::Integer(keep.0)],
        )
        .await,
        2
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM lyrics WHERE track_id = ?1 AND origin = 'user'",
            vec![Value::Integer(keep.0)],
        )
        .await,
        2
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM downloads WHERE state = 'done' AND version_id = ?1",
            vec![Value::Integer(version_c.0)],
        )
        .await,
        1,
        "finished downloads stay"
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM downloads WHERE version_id = ?1",
            vec![Value::Integer(version_a.0)],
        )
        .await,
        1,
        "the best waiting download goes on"
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM downloads WHERE version_id = ?1",
            vec![Value::Integer(version_b.0)],
        )
        .await,
        0,
        "the other waiting download is dropped"
    );

    harness::exec(
        &db,
        "INSERT INTO version_state(version_id, field, seen, base, base_at) VALUES (?1, 'liked', 1, 1, 1234) \
         ON CONFLICT(version_id, field) DO UPDATE SET base = 1, base_at = 1234, seen = 1",
        vec![Value::Integer(version_b.0)],
    )
    .await;
    let split = repo.split(version_b).await.unwrap();
    assert_ne!(split, keep, "split by hand makes another song");
    assert_eq!(
        repo.track(keep).await.unwrap().versions.len(),
        2,
        "the kept song loses the split version"
    );
    let split_track = repo.track(split).await.unwrap();
    assert_eq!(split_track.versions.len(), 1);
    assert_eq!(split_track.versions[0].id, version_b);
    assert_eq!(split_track.versions[0].item, "b1");
    let pin: String = db
        .read({
            let item = "b1".to_owned();
            move |conn| {
                conn.query_row(
                    "SELECT pin FROM track_pins WHERE source_id = ?1 AND item = ?2",
                    rusqlite::params![server.0, item],
                    |row| row.get(0),
                )
            }
        })
        .await
        .unwrap();
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM tracks WHERE id = ?1 AND pin = ?2",
            vec![Value::Integer(split.0), Value::Text(pin.clone())],
        )
        .await,
        1,
        "the split song carries the pin"
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM tracks WHERE id = ?1 AND instr(match_key, '#') > 0 \
             AND match_key = 'merge|b#' || ?2",
            vec![Value::Integer(split.0), Value::Text(pin)],
        )
        .await,
        1,
        "the split song's key has #pin"
    );
    let (base, base_at): (Option<i64>, Option<i64>) = db
        .read(move |conn| {
            conn.query_row(
                "SELECT base, base_at FROM version_state WHERE version_id = ?1 AND field = 'liked'",
                [version_b.0],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
        })
        .await
        .unwrap();
    assert_eq!(base, None, "the split version forgets its base");
    assert_eq!(base_at, Some(1234), "but keeps base_at");
    repo.join(keep, split).await.unwrap();
    assert_eq!(repo.track(keep).await.unwrap().versions.len(), 3);

    let x = harness::upsert(
        &db,
        &repo,
        local,
        crate::song_args!(
            "x",
            "x",
            "x|a",
            100_000,
            None,
            None,
            None,
            &[("A", "a")],
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let y = harness::upsert(
        &db,
        &repo,
        local,
        crate::song_args!(
            "y",
            "y",
            "y|a",
            100_000,
            None,
            None,
            None,
            &[("A", "a")],
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    harness::user_lyrics(&db, x, "", "mine").await;
    harness::user_lyrics(&db, y, "", "also mine").await;
    let error = repo.join(x, y).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    assert_eq!(repo.track(x).await.unwrap().versions.len(), 1);
    assert_eq!(repo.track(y).await.unwrap().versions.len(), 1);
}

pub async fn own_lyrics_follow_a_joined_song() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Local", "local").await;
    let mut songs = Vec::new();
    for (item, title, key) in [("a", "Song", "song|a"), ("b", "Song (live)", "song|b")] {
        let args = crate::song_args!(
            item,
            title,
            key,
            100_000,
            None,
            None,
            None,
            &[("Artist", "artist")],
            &[],
            None,
            "flac",
            "",
            10
        );
        songs.push(harness::upsert(&db, &repo, source, args).await);
    }
    let media = MediaRepo::new(db.clone());
    let save = |track: TrackId, origin: LyricsOrigin, lang: &str, text: &str| {
        media.save_lyrics(StoredLyrics {
            track,
            origin,
            lang: Some(lang.to_owned()),
            format: LyricsFormat::Plain,
            body: text.to_owned(),
            lines: vec![WordLine {
                start_ms: None,
                text: text.to_owned(),
            }],
            chosen: true,
            offset_ms: 0,
            fetched_at: 1,
        })
    };
    let searched = async |word: &str| {
        let hits = SearchRepo::new(db.clone()).search(word, 10).await.unwrap();
        hits.lyrics.iter().map(|hit| hit.track.id).collect::<Vec<_>>()
    };
    save(songs[0], LyricsOrigin::Lrclib, "en", "found somewhere")
        .await
        .unwrap();
    save(songs[1], LyricsOrigin::User, "ja", "written myself")
        .await
        .unwrap();
    assert_eq!(searched("somewhere").await, [songs[0]]);

    assert!(harness::join(&repo, songs[0], songs[1]).await);

    assert_eq!(
        media.chosen_lyrics(songs[0]).await.unwrap().unwrap().origin,
        LyricsOrigin::User
    );
    assert_eq!(searched("myself").await, [songs[0]]);
    assert!(
        searched("somewhere").await.is_empty(),
        "only the chosen lyrics are searched"
    );
    assert_eq!(
        media.lyrics(songs[0]).await.unwrap().len(),
        2,
        "the others can be chosen again"
    );
}
