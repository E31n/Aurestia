//! One test per part of the library contract: matching, lengths and deluxe editions.

use std::collections::BTreeSet;

use au_contracts::engine::{AlbumFilter, AlbumSort, AlbumSortKey, TrackFilter, TrackSort, TrackSortKey};
use au_contracts::model::{AlbumRef, Availability, Codec};

use super::harness;

pub async fn same_song_from_two_sources_is_one_track() {
    let (db, repo) = harness::open().await;
    let local = harness::add_source(&db, "Local", "local").await;
    let server = harness::add_source(&db, "Server", "subsonic").await;
    let first = harness::upsert(
        &db,
        &repo,
        local,
        crate::song_args!(
            "a1",
            "Yoru",
            "yoru|x",
            200_000,
            Some("Deluxe"),
            Some(1),
            Some(11),
            &[("Yoasobi", "yoasobi")],
            &["J-Pop"],
            None,
            "flac",
            "yoru",
            0
        ),
    )
    .await;
    let second = harness::upsert(
        &db,
        &repo,
        server,
        crate::song_args!(
            "b1",
            "Yoru",
            "yoru|x",
            201_000,
            Some("Original"),
            Some(1),
            Some(1),
            &[("Yoasobi", "yoasobi")],
            &["Anime"],
            None,
            "mp3",
            "yoru",
            0
        ),
    )
    .await;
    assert_eq!(first, second, "equal keys and 1 s difference give one track");
    let track = repo.track(first).await.unwrap();
    assert_eq!(track.versions.len(), 2, "one track with two versions");
    assert_eq!(track.versions[0].source, local, "FLAC from the local source first");
    assert_eq!(track.versions[0].format.codec, Codec::Flac);
    assert_eq!(track.versions[0].availability, Availability::Local);
    assert_eq!(
        track.versions[0].album.as_ref().map(|album| album.title.as_str()),
        Some("Deluxe")
    );
    assert_eq!(track.versions[1].source, server);
    assert_eq!(track.versions[1].format.codec, Codec::Mp3);
    assert_eq!(track.versions[1].availability, Availability::Online);
    assert_eq!(
        track.versions[1].album.as_ref().map(|album| album.title.as_str()),
        Some("Original")
    );
    assert_eq!(track.title, "Yoru");
    assert_eq!(track.album.as_ref().map(|album| album.title.as_str()), Some("Deluxe"));
    assert_eq!(track.disc_no, Some(1));
    assert_eq!(track.track_no, Some(11));
    assert_eq!(track.artists.len(), 1);
    assert_eq!(track.genres, vec!["J-Pop".to_owned()]);
    assert_eq!(track.year, None);
    assert!(
        repo.find_by_match_key("yoru|x")
            .await
            .unwrap()
            .is_some_and(|found| found.id == first),
        "found by its match key"
    );
}

/// Some sources do not say how long their songs are. Playing one tells, and the next scan takes it away from nobody.
pub async fn a_learned_length_stays() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Radio", "plugin").await;
    let song = |title: &'static str, ms| harness::Args {
        item: "a1",
        title,
        key: "song|x",
        ms,
        album: Some("Album"),
        disc: Some(1),
        no: Some(1),
        artists: &[("Artist", "artist")],
        genres: &[],
        mbid: None,
        codec: "mp3",
        reading: "",
        at: 0,
    };
    let track = harness::upsert(&db, &repo, source, song("Song", 0)).await;
    let version = harness::version_of(&db, source, "a1").await;
    assert!(repo.learn_length(version, 215_000).await.unwrap());
    assert_eq!(repo.track(track).await.unwrap().duration_ms, 215_000);
    assert!(!repo.learn_length(version, 9_000).await.unwrap(), "it is known already");

    for title in ["Song", "Song, corrected"] {
        let again = harness::upsert(&db, &repo, source, song(title, 0)).await;
        assert_eq!(again, track);
        let stored = repo.track(track).await.unwrap();
        assert_eq!((stored.title.as_str(), stored.duration_ms), (title, 215_000));
    }
    harness::upsert(&db, &repo, source, song("Song", 214_000)).await;
    assert_eq!(
        repo.track(track).await.unwrap().duration_ms,
        214_000,
        "the source says it now"
    );
}

pub async fn different_length_stays_apart() {
    let (db, repo) = harness::open().await;
    let local = harness::add_source(&db, "Local", "local").await;
    let server = harness::add_source(&db, "Server", "subsonic").await;
    let first = harness::upsert(
        &db,
        &repo,
        local,
        crate::song_args!(
            "a1",
            "Song",
            "song|x",
            200_000,
            Some("Album"),
            Some(1),
            Some(1),
            &[("Artist", "artist")],
            &[],
            None,
            "flac",
            "",
            0
        ),
    )
    .await;
    let second = harness::upsert(
        &db,
        &repo,
        server,
        crate::song_args!(
            "b1",
            "Song",
            "song|x",
            209_000,
            Some("Album"),
            Some(1),
            Some(1),
            &[("Artist", "artist")],
            &[],
            None,
            "mp3",
            "",
            0
        ),
    )
    .await;
    assert_ne!(first, second, "9 s difference stays two tracks");
    assert_eq!(repo.track(first).await.unwrap().versions.len(), 1);
    assert_eq!(repo.track(second).await.unwrap().versions.len(), 1);
    assert_eq!(
        repo.tracks(
            TrackFilter::All,
            TrackSort {
                by: TrackSortKey::Title,
                descending: false
            },
            0,
            50
        )
        .await
        .unwrap()
        .total,
        2
    );
}

pub async fn deluxe_and_original_both_complete() {
    let (db, repo) = harness::open().await;
    let local = harness::add_source(&db, "Local", "local").await;
    let server = harness::add_source(&db, "Server", "subsonic").await;
    for index in 0..10u16 {
        let channel = format!("rec{index}");
        let title = format!("Song {index}");
        let key = format!("song{index}|artist");
        let item_a = format!("local-{index}");
        let item_b = format!("server-{index}");
        harness::upsert(
            &db,
            &repo,
            local,
            crate::song_args!(
                item_a.as_str(),
                title.as_str(),
                key.as_str(),
                180_000,
                Some("Original"),
                Some(1),
                Some(index + 1),
                &[("Artist", "artist")],
                &["Pop"],
                Some(channel.as_str()),
                "flac",
                "",
                0
            ),
        )
        .await;
        harness::upsert(
            &db,
            &repo,
            server,
            crate::song_args!(
                item_b.as_str(),
                title.as_str(),
                key.as_str(),
                180_000,
                Some("Deluxe"),
                Some(1),
                Some(index + 11),
                &[("Artist", "artist")],
                &["Pop"],
                Some(channel.as_str()),
                "mp3",
                "",
                0
            ),
        )
        .await;
    }
    assert_eq!(
        repo.tracks(
            TrackFilter::All,
            TrackSort {
                by: TrackSortKey::Title,
                descending: false
            },
            0,
            50
        )
        .await
        .unwrap()
        .total,
        10,
        "10 shared recordings give 10 tracks"
    );
    let albums = repo
        .albums(
            AlbumFilter::All,
            AlbumSort {
                by: AlbumSortKey::Title,
                descending: false,
            },
            0,
            50,
        )
        .await
        .unwrap();
    assert_eq!(albums.total, 2, "both albums exist");
    let original = albums.items.iter().find(|album| album.title == "Original").unwrap();
    let deluxe = albums.items.iter().find(|album| album.title == "Deluxe").unwrap();
    let mut sets = Vec::new();
    for (album, start) in [(original, 1u16), (deluxe, 11u16)] {
        let detail = repo.album(album.id).await.unwrap();
        assert_eq!(detail.album.track_count, 10);
        assert_eq!(detail.album.duration_ms, 10 * 180_000);
        assert_eq!(detail.discs.len(), 1);
        assert_eq!(detail.discs[0].len(), 10, "every album page lists all of its tracks");
        let mut ids = BTreeSet::new();
        let mut numbers = Vec::new();
        for track in &detail.discs[0] {
            assert_eq!(
                track.album,
                Some(AlbumRef {
                    id: album.id,
                    title: album.title.clone()
                })
            );
            assert_eq!(track.disc_no, Some(1));
            numbers.push(track.track_no.unwrap());
            ids.insert(track.id);
        }
        numbers.sort_unstable();
        assert_eq!(
            numbers,
            (start..start + 10).collect::<Vec<_>>(),
            "numbers of that album"
        );
        assert_eq!(ids.len(), 10, "each once");
        sets.push(ids);
    }
    assert_eq!(sets[0], sets[1], "both albums list the same 10 tracks");
}
