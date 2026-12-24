//! Removing a source keeps every song the user touched.

use au_contracts::error::ErrorCode;
use rusqlite::types::Value;

use super::harness;

pub async fn removing_source_keeps_what_the_user_touched() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "S", "local").await;
    let mut tracks = Vec::new();
    for index in 0..9u16 {
        let item = format!("touched-{index}");
        let title = format!("Touched {index}");
        let key = format!("touched-{index}|a");
        tracks.push(harness::keyed(&crate::song_args!(
            item.as_str(),
            title.as_str(),
            key.as_str(),
            100_000,
            Some("Touched Album"),
            Some(1),
            Some(index + 1),
            &[("Artist", "artist")],
            &["Rock"],
            None,
            "flac",
            "",
            0
        )));
    }
    for (item, title, key) in [("u1", "Zebra", "zebra|a"), ("u2", "Quokka", "quokka|a")] {
        tracks.push(harness::keyed(&crate::song_args!(
            item,
            title,
            key,
            100_000,
            Some("Gone Album"),
            Some(1),
            Some(1),
            &[("Other", "other")],
            &["Rock"],
            None,
            "flac",
            "",
            0
        )));
    }
    repo.upsert(source, tracks).await.unwrap();
    let mut ids = Vec::new();
    for index in 0..9u16 {
        let item = format!("touched-{index}");
        ids.push(harness::track_of(&db, source, &item).await);
    }
    let u1 = harness::track_of(&db, source, "u1").await;
    let u2 = harness::track_of(&db, source, "u2").await;
    let albums_before = harness::scalar(&db, "SELECT count(*) FROM albums", vec![]).await;
    let (liked, rated, bookmarked, trimmed, pinned, played, lyrics, playlist, queue) =
        (ids[0], ids[1], ids[2], ids[3], ids[4], ids[5], ids[6], ids[7], ids[8]);
    harness::like(&db, liked).await;
    harness::set_rating(&db, rated, Some(4)).await;
    harness::exec(
        &db,
        "INSERT INTO bookmarks(track_id, start_ms, label, created_at) VALUES (?1, 0, 'b', 0)",
        vec![Value::Integer(bookmarked.0)],
    )
    .await;
    harness::exec(
        &db,
        "UPDATE tracks SET trim_start_ms = 100 WHERE id = ?1",
        vec![Value::Integer(trimmed.0)],
    )
    .await;
    harness::exec(
        &db,
        "UPDATE tracks SET pin = 'user-pin' WHERE id = ?1",
        vec![Value::Integer(pinned.0)],
    )
    .await;
    harness::exec(
        &db,
        "INSERT INTO plays(track_id, started_at, played_ms, completed, device) VALUES (?1, 0, 1000, 1, 'test')",
        vec![Value::Integer(played.0)],
    )
    .await;
    harness::user_lyrics(&db, lyrics, "", "mine").await;
    let playlist_id = harness::insert_id(
        &db,
        "INSERT INTO playlists(name, kind, updated_at) VALUES ('P', 'manual', 0)",
        vec![],
    )
    .await;
    harness::exec(
        &db,
        "INSERT INTO playlist_items(playlist_id, rank, track_id, added_at) VALUES (?1, 'a', ?2, 0)",
        vec![Value::Integer(playlist_id), Value::Integer(playlist.0)],
    )
    .await;
    let queue_id = harness::insert_id(
        &db,
        "INSERT INTO queues(name, icon, sort, updated_at) VALUES ('Q', 'q', 0, 0)",
        vec![],
    )
    .await;
    harness::exec(
        &db,
        "INSERT INTO queue_items(queue_id, ordinal, base_order, play_order, track_id, origin) \
         VALUES (?1, 0, 0, 0, ?2, 'context')",
        vec![Value::Integer(queue_id), Value::Integer(queue.0)],
    )
    .await;
    assert_eq!(harness::find(&db, "zebra").await, vec![u1]);
    repo.remove_source(source).await.unwrap();
    for (position, id) in ids.iter().enumerate() {
        let track = repo.track(*id).await.unwrap();
        assert!(
            track.versions.is_empty(),
            "touched track {position} stays with no versions"
        );
        assert_eq!(track.id, *id);
    }
    assert!(repo.track(liked).await.unwrap().state.liked);
    assert_eq!(repo.track(rated).await.unwrap().state.rating, Some(4));
    assert_eq!(repo.track(trimmed).await.unwrap().trim.start_ms, 100);
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM tracks WHERE id = ?1 AND pin = 'user-pin'",
            vec![Value::Integer(pinned.0)],
        )
        .await,
        1,
        "pinned track keeps its pin"
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM bookmarks WHERE track_id = ?1",
            vec![Value::Integer(bookmarked.0)],
        )
        .await,
        1
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM plays WHERE track_id = ?1",
            vec![Value::Integer(played.0)],
        )
        .await,
        1
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM lyrics WHERE track_id = ?1 AND origin = 'user'",
            vec![Value::Integer(lyrics.0)],
        )
        .await,
        1
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM playlist_items WHERE track_id = ?1",
            vec![Value::Integer(playlist.0)],
        )
        .await,
        1
    );
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM queue_items WHERE track_id = ?1",
            vec![Value::Integer(queue.0)],
        )
        .await,
        1
    );
    for gone in [u1, u2] {
        assert_eq!(repo.track(gone).await.unwrap_err().code, ErrorCode::NotFound);
    }
    assert!(harness::find(&db, "zebra").await.is_empty());
    assert!(harness::find(&db, "quokka").await.is_empty());
    assert_eq!(
        harness::scalar(&db, "SELECT count(*) FROM albums", vec![]).await,
        albums_before,
        "its album stays"
    );
    assert_eq!(
        repo.album(au_contracts::ids::AlbumId(
            harness::scalar(&db, "SELECT id FROM albums WHERE title = 'Gone Album'", vec![]).await
        ))
        .await
        .unwrap()
        .album
        .title,
        "Gone Album"
    );
}
