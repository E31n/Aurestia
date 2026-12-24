//! Known items, compilations and folder listings.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::engine::{AlbumFilter, AlbumSort, AlbumSortKey, TrackFilter, TrackSort, TrackSortKey};
use au_contracts::ids::TrackId;
use au_contracts::library::{KeyedAlbum, KeyedName};
use au_contracts::provider::Stamp;

use super::harness;

pub async fn known_lists_every_item() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "S", "local").await;
    let other = harness::add_source(&db, "O", "local").await;
    let mut one = harness::keyed(&crate::song_args!(
        "i1",
        "One",
        "one|a",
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
    ));
    one.remote.size_bytes = Some(1234);
    one.remote.modified_at = Some(1_700_000_000_000);
    let mut two = harness::keyed(&crate::song_args!(
        "i2",
        "Two",
        "two|a",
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
    ));
    two.remote.size_bytes = Some(5678);
    two.remote.modified_at = Some(1_700_000_000_500);
    repo.upsert(source, vec![one, two]).await.unwrap();
    let mut foreign = harness::keyed(&crate::song_args!(
        "i3",
        "Three",
        "three|a",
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
    ));
    foreign.remote.size_bytes = Some(99);
    foreign.remote.modified_at = Some(10);
    repo.upsert(other, vec![foreign]).await.unwrap();
    harness::missing(&repo, source, &["i1"], 10).await;
    let mut expected = BTreeMap::new();
    expected.insert(
        "i1".to_owned(),
        Stamp {
            size_bytes: Some(1234),
            modified_at: Some(1_700_000_000_000),
        },
    );
    expected.insert(
        "i2".to_owned(),
        Stamp {
            size_bytes: Some(5678),
            modified_at: Some(1_700_000_000_500),
        },
    );
    assert_eq!(
        repo.known(source).await.unwrap(),
        expected,
        "known lists every item with size and time"
    );
    let mut changed = harness::keyed(&crate::song_args!(
        "i2",
        "Two",
        "two|a",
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
    ));
    changed.remote.size_bytes = Some(7777);
    changed.remote.modified_at = Some(1_700_000_000_999);
    repo.upsert(source, vec![changed]).await.unwrap();
    let known = repo.known(source).await.unwrap();
    assert_eq!(
        known.get("i2"),
        Some(&Stamp {
            size_bytes: Some(7777),
            modified_at: Some(1_700_000_000_999),
        }),
        "known follows a changed item"
    );
}

pub async fn compilation_is_one_album() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Local", "local").await;
    let mut tracks = Vec::with_capacity(12);
    for index in 0..12u16 {
        let artist_name = format!("Artist {index}");
        let artist_key = format!("artist-{index}");
        let item = format!("item-{index}");
        let title = format!("Track {index}");
        let key = format!("track-{index}|{artist_key}");
        let artists = [(artist_name.as_str(), artist_key.as_str())];
        let mut track = harness::keyed(&crate::song_args!(
            item.as_str(),
            title.as_str(),
            key.as_str(),
            120_000 + u32::from(index) * 1000,
            Some("Compilation"),
            Some(1),
            Some(index + 1),
            &artists,
            &["Mixed"],
            None,
            "flac",
            "",
            1000
        ));
        track.album = Some(KeyedAlbum {
            title: "Compilation".to_owned(),
            key: "compilation|various artists".to_owned(),
            artist: Some(KeyedName {
                name: "Various Artists".to_owned(),
                key: "various artists".to_owned(),
            }),
            compilation: true,
        });
        track.remote.album_artist = Some("Various Artists".to_owned());
        track.remote.compilation = Some(true);
        track.remote.year = Some(2024);
        tracks.push(track);
    }
    let stats = repo.upsert(source, tracks).await.unwrap();
    assert_eq!(stats.new_tracks, 12);
    assert_eq!(stats.new_versions, 12);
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
        12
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
    assert_eq!(albums.total, 1, "12 artists with one album artist make one album");
    let album = &albums.items[0];
    assert_eq!(album.title, "Compilation");
    assert!(album.compilation);
    assert_eq!(
        album.artist.as_ref().map(|artist| artist.name.as_str()),
        Some("Various Artists")
    );
    assert_eq!(album.track_count, 12);
    let detail = repo.album(album.id).await.unwrap();
    assert_eq!(detail.discs.len(), 1);
    assert_eq!(detail.discs[0].len(), 12);
    let numbers: Vec<u16> = detail.discs[0].iter().map(|track| track.track_no.unwrap()).collect();
    assert_eq!(numbers, (1..=12).collect::<Vec<_>>());
    assert_eq!(
        repo.albums(
            AlbumFilter::Compilations,
            AlbumSort {
                by: AlbumSortKey::Title,
                descending: false
            },
            0,
            50
        )
        .await
        .unwrap()
        .total,
        1
    );
    let various = album.artist.as_ref().unwrap().id;
    assert_eq!(
        repo.albums(
            AlbumFilter::Artist(various),
            AlbumSort {
                by: AlbumSortKey::Title,
                descending: false
            },
            0,
            50
        )
        .await
        .unwrap()
        .total,
        1
    );
    let artists = repo.artists(0, 100).await.unwrap();
    let names: BTreeSet<&str> = artists.items.iter().map(|artist| artist.name.as_str()).collect();
    assert!(names.iter().any(|name| *name == "Various Artists"));
    assert_eq!(
        artists
            .items
            .iter()
            .filter(|artist| artist.name.starts_with("Artist "))
            .count(),
        12
    );
    for index in 0..12 {
        let name = format!("Artist {index}");
        let artist = artists.items.iter().find(|artist| artist.name == name).unwrap();
        assert_eq!(
            repo.albums(
                AlbumFilter::Artist(artist.id),
                AlbumSort {
                    by: AlbumSortKey::Title,
                    descending: false
                },
                0,
                50
            )
            .await
            .unwrap()
            .total,
            1,
            "each artist appears on the compilation album"
        );
    }
}

pub async fn folder_listing_matches_disk() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Local", "local").await;
    let definitions = [
        ("t1", "Song One", "song1|a", "Music/A/B/song1.flac"),
        ("t2", "Sub Song", "sub|a", "Music/A/B/Sub/sub.flac"),
        ("t3", "Deep Song", "deep|a", "Music/A/B/Sub/Deep/deep.flac"),
        ("t4", "Other", "other|a", "Music/A/C/other.flac"),
        ("t5", "Song Three", "song3|a", "Music/A/B/song3.flac"),
        ("t6", "Windows", "win|a", "Music\\A\\B\\win.flac"),
        ("t7", "Gone", "gone|a", "Music/A/B/gone.flac"),
    ];
    for (item, title, key, path) in definitions {
        let mut track = harness::keyed(&crate::song_args!(
            item,
            title,
            key,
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
        ));
        track.remote.path = Some(path.to_owned());
        repo.upsert(source, vec![track]).await.unwrap();
    }
    harness::missing(&repo, source, &["t7"], 10).await;
    let t1 = harness::track_of(&db, source, "t1").await;
    let t5 = harness::track_of(&db, source, "t5").await;
    let t6 = harness::track_of(&db, source, "t6").await;
    let page = repo.folder(source, "Music/A/B".to_owned(), 0, 50).await.unwrap();
    assert_eq!(page.path, "Music/A/B");
    assert_eq!(page.parent.as_deref(), Some("Music/A"));
    assert_eq!(page.folders.len(), 1, "only direct subfolders");
    assert_eq!(page.folders[0].name, "Sub");
    assert_eq!(page.folders[0].path, "Music/A/B/Sub");
    assert_eq!(
        page.folders[0].tracks, 2,
        "Sub and its Deep child are two tracks below it"
    );
    assert_eq!(page.tracks.total, 3, "only direct tracks");
    let ids: Vec<TrackId> = page.tracks.items.iter().map(|track| track.id).collect();
    assert_eq!(ids, vec![t1, t5, t6]);
    let sub = repo.folder(source, "Music/A/B/Sub".to_owned(), 0, 50).await.unwrap();
    assert_eq!(sub.parent.as_deref(), Some("Music/A/B"));
    assert_eq!(sub.folders.len(), 1);
    assert_eq!(sub.folders[0].name, "Deep");
    assert_eq!(sub.folders[0].tracks, 1);
    assert_eq!(sub.tracks.total, 1);
    assert_eq!(sub.tracks.items[0].id, harness::track_of(&db, source, "t2").await);
    let root = repo.folder(source, "".to_owned(), 0, 50).await.unwrap();
    assert_eq!(root.path, "");
    assert_eq!(root.parent, None);
    assert_eq!(root.tracks.total, 0);
    assert_eq!(root.folders.len(), 1);
    assert_eq!(root.folders[0].name, "Music");
    assert_eq!(root.folders[0].tracks, 6, "t7 is missing");
    let c = repo.folder(source, "Music/A/C".to_owned(), 0, 50).await.unwrap();
    assert_eq!(c.parent.as_deref(), Some("Music/A"));
    assert!(c.folders.is_empty());
    assert_eq!(c.tracks.total, 1);
    let first = repo.folder(source, "Music/A/B".to_owned(), 0, 2).await.unwrap();
    assert_eq!(first.tracks.total, 3);
    assert_eq!(first.tracks.items.len(), 2);
    let second = repo.folder(source, "Music/A/B".to_owned(), 2, 10).await.unwrap();
    assert_eq!(second.tracks.total, 3);
    assert_eq!(second.tracks.items.len(), 1);
    assert_eq!(second.tracks.offset, 2);
    repo.set_enabled(source, false).await.unwrap();
    let hidden = repo.folder(source, "Music/A/B".to_owned(), 0, 50).await.unwrap();
    assert_eq!(hidden.tracks.total, 0);
    assert!(hidden.folders.is_empty());
    repo.set_enabled(source, true).await.unwrap();
    let shown = repo.folder(source, "Music/A/B".to_owned(), 0, 50).await.unwrap();
    assert_eq!(shown.tracks.total, 3);
    assert_eq!(repo.track(t1).await.unwrap().versions.len(), 1);
}
