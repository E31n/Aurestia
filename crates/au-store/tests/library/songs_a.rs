//! First half of the cases of `plan/tools/songs.py`, on one shared library.

use au_contracts::ids::{SourceId, TrackId};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use rusqlite::types::Value;

use super::harness;

pub(super) const DEFAULT_ARTISTS: &[(&str, &str)] = &[("A", "a")];

pub(super) async fn renamed(
    db: &Db,
    repo: &LibraryRepo,
    src: SourceId,
    ids: bool,
    album: &'static str,
    number: u16,
    at: i64,
) -> TrackId {
    let item = format!("{album}/{number}");
    let mbid = if ids { Some(number.to_string()) } else { None };
    harness::upsert(
        db,
        repo,
        src,
        crate::song_args!(
            item.as_str(),
            "Theme",
            "theme|a",
            60_000,
            Some(album),
            Some(1),
            Some(number),
            DEFAULT_ARTISTS,
            &[],
            mbid.as_deref(),
            "flac",
            "",
            at
        ),
    )
    .await
}

pub async fn run(db: &Db, repo: &LibraryRepo, a: SourceId, b: SourceId) {
    let t = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "a1",
            "Yoru (Deluxe)",
            "yoru|x",
            200_000,
            Some("Deluxe"),
            Some(1),
            Some(11),
            &[("Yoasobi", "yoasobi"), ("Guest", "guest")],
            &["J-Pop"],
            None,
            "flac",
            "yoru deluxe",
            0
        ),
    )
    .await;
    let same = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "b1",
            "Yoru",
            "yoru|x",
            201_000,
            Some("Original"),
            Some(1),
            Some(1),
            &[("YOASOBI", "y2")],
            &["Anime"],
            None,
            "mp3",
            "yoru",
            0
        ),
    )
    .await;
    assert_eq!(same, t, "the same song from two sources is one");

    harness::switch(db, repo, a, false).await;
    assert_eq!(
        harness::shown(db, t).await,
        (
            "Yoru".to_owned(),
            "yoru".to_owned(),
            0,
            Some("YOASOBI".to_owned()),
            Some("Anime".to_owned())
        ),
        "one source off: the other one speaks for itself"
    );
    assert_eq!(
        harness::find(db, "anime").await,
        vec![t],
        "one source off: found by search"
    );
    assert!(
        harness::find(db, "deluxe").await.is_empty(),
        "one source off: old tags gone"
    );
    harness::switch(db, repo, b, false).await;
    assert_eq!(harness::shown(db, t).await.2, 1, "both off: hidden");
    assert!(
        harness::find(db, "anime").await.is_empty(),
        "both off: also from search"
    );
    harness::switch(db, repo, a, true).await;
    harness::switch(db, repo, b, true).await;
    assert_eq!(
        harness::shown(db, t).await,
        (
            "Yoru (Deluxe)".to_owned(),
            "yoru deluxe".to_owned(),
            0,
            Some("Yoasobi,Guest".to_owned()),
            Some("J-Pop".to_owned())
        ),
        "both back: as before"
    );
    assert_eq!(
        harness::find(db, "deluxe").await,
        vec![t],
        "both back: search as before"
    );

    let h = harness::add_source(db, "Server", "subsonic").await;
    let s = harness::upsert(
        db,
        repo,
        h,
        crate::song_args!(
            "h1",
            "Online",
            "online|x",
            100_000,
            Some("Quagga Album"),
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
    let small = harness::add_source(db, "Small", "jellyfin").await;
    harness::upsert(
        db,
        repo,
        small,
        crate::song_args!(
            "h2",
            "Saved",
            "online|x",
            100_000,
            Some("Quagga Album"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "mp3",
            "",
            0
        ),
    )
    .await;
    assert_eq!(harness::find(db, "quagga").await, vec![s], "found by its album");
    assert_eq!(
        harness::shown(db, s).await.0,
        "Online",
        "found by its album shows the server"
    );
    let saved = harness::version_of(db, small, "h2").await;
    harness::download(db, saved, "done").await;
    repo.switched(small).await.unwrap();
    assert_eq!(
        harness::shown(db, s).await.0,
        "Saved",
        "a downloaded MP3 speaks before a FLAC on a server"
    );
    harness::like(db, s).await;
    harness::exec(
        db,
        "UPDATE sources SET enabled = 0 WHERE name IN ('Server', 'Small')",
        vec![],
    )
    .await;
    repo.switched(h).await.unwrap();
    repo.remove_source(h).await.unwrap();
    repo.remove_source(small).await.unwrap();
    assert_eq!(
        harness::shown(db, s).await.2,
        0,
        "a liked song whose switched off sources are removed is still there"
    );
    assert_eq!(
        harness::find(db, "quagga").await,
        vec![s],
        "a liked song whose sources are removed is still found"
    );

    let first = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "r1",
            "Interlude",
            "inter|a",
            60_000,
            Some("Album"),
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
    let second = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "r11",
            "Interlude",
            "inter|a",
            60_000,
            Some("Album"),
            Some(1),
            Some(11),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let other = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "rb",
            "Interlude",
            "inter|a",
            60_500,
            Some("Album"),
            None,
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "mp3",
            "",
            0
        ),
    )
    .await;
    assert!(
        first != second && other == first,
        "twice on an album: two songs, another source joins the right one"
    );
    let again_first = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "r1",
            "Interlude",
            "inter|a",
            60_000,
            Some("Album"),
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
    let again_second = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "r11",
            "Interlude",
            "inter|a",
            60_000,
            Some("Album"),
            Some(1),
            Some(11),
            DEFAULT_ARTISTS,
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let again_other = harness::upsert(
        db,
        repo,
        b,
        crate::song_args!(
            "rb",
            "Interlude",
            "inter|a",
            60_500,
            Some("Album"),
            None,
            Some(1),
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
        [again_first, again_second, again_other],
        [first, second, first],
        "scanned again: nothing moves"
    );
    let album = harness::scalar(db, "SELECT id FROM albums WHERE title = 'Album'", vec![]).await;
    let numbers = harness::pairs_i64(
        db,
        "SELECT track_id, min(track_no) FROM track_versions WHERE album_id = ?1 \
         GROUP BY track_id ORDER BY 2",
        vec![Value::Integer(album)],
    )
    .await;
    assert_eq!(
        numbers,
        vec![(first.0, 1), (second.0, 11)],
        "the album page has both, once each, with their numbers"
    );
    let mp3_same_place = harness::upsert(
        db,
        repo,
        a,
        crate::song_args!(
            "r1.mp3",
            "Interlude",
            "inter|a",
            60_010,
            Some("Album"),
            Some(1),
            Some(1),
            DEFAULT_ARTISTS,
            &[],
            None,
            "mp3",
            "",
            0
        ),
    )
    .await;
    assert_eq!(mp3_same_place, first, "FLAC and MP3 of one place are one song");

    super::songs_a_orders::run(db, repo, a, b).await;
    super::songs_a_more::run(db, repo, a, b).await;
}
