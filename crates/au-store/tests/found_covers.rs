//! Found covers: remembering them by match key, filling empty covers, and keeping source covers.
#![cfg(test)]
#![cfg(not(target_family = "wasm"))]

use au_contracts::engine::{AlbumFilter, AlbumSort, TrackFilter, TrackSort};
use au_contracts::ids::{AlbumId, ArtistId, SourceId, TrackId};
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack};
use au_contracts::model::{AudioFormat, Codec, ReplayGain};
use au_contracts::provider::RemoteTrack;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{FOUND_COVER_TTL_MS, MediaRepo};
use au_testkit::FakeRuntime;

const NOW: i64 = 1_000_000_000;

async fn open() -> (Db, LibraryRepo, MediaRepo) {
    let db = Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        FakeRuntime::new(),
    )
    .await
    .expect("the test database opens");
    let library = LibraryRepo::new(db.clone());
    let media = MediaRepo::new(db.clone());
    (db, library, media)
}

async fn add_source(db: &Db) -> SourceId {
    db.write("test source", |tx| {
        tx.execute(
            "INSERT INTO sources(kind, name, created_at) VALUES ('local', 'Files', 0)",
            [],
        )?;
        Ok(SourceId(tx.last_insert_rowid()))
    })
    .await
    .expect("a source")
}

fn keyed(item: &str, title: &str, artist: &str, album: Option<&str>, cover: Option<&str>) -> KeyedTrack {
    let artist_key = artist.to_lowercase();
    let track_key = format!("{}|{}", title.to_lowercase(), artist_key);
    let album_key = album.map(|title| format!("{}|{}", title.to_lowercase(), artist_key));
    KeyedTrack {
        remote: RemoteTrack {
            item: item.into(),
            title: title.into(),
            artists: vec![artist.into()],
            album: album.map(str::to_owned),
            album_artist: album.map(|_| artist.to_owned()),
            disc_no: Some(1),
            track_no: Some(1),
            year: Some(2016),
            genres: Vec::new(),
            duration_ms: 200_000,
            format: AudioFormat {
                codec: Codec::Flac,
                sample_rate_hz: Some(44_100),
                bit_depth: Some(16),
                channels: Some(2),
                bitrate_kbps: None,
            },
            size_bytes: Some(1_000),
            path: None,
            cover_key: cover.map(str::to_owned),
            mbid_recording: None,
            mbid_album: album.map(|_| "mbid-album".into()),
            gain: ReplayGain::default(),
            liked: None,
            rating: None,
            play_count: None,
            last_played_at: None,
            added_at: Some(1_000),
            modified_at: Some(1_000),
            compilation: Some(false),
        },
        key: track_key,
        sort_title: title.to_lowercase(),
        artists: vec![KeyedName {
            name: artist.into(),
            key: artist_key.clone(),
        }],
        album: album.map(|title| KeyedAlbum {
            title: title.into(),
            key: album_key.unwrap_or_default(),
            artist: Some(KeyedName {
                name: artist.into(),
                key: artist_key,
            }),
            compilation: false,
        }),
        reading: String::new(),
    }
}

fn album_key(title: &str, artist: &str) -> String {
    format!("{}|{}", title.to_lowercase(), artist.to_lowercase())
}

async fn seed(db: &Db, library: &LibraryRepo, songs: Vec<KeyedTrack>) -> SourceId {
    let source = add_source(db).await;
    library.upsert(source, songs).await.expect("the songs are stored");
    source
}

async fn track_id(library: &LibraryRepo, title: &str) -> TrackId {
    let page = library
        .tracks(TrackFilter::All, TrackSort::default(), 0, 50)
        .await
        .expect("the tracks");
    page.items
        .into_iter()
        .find(|track| track.title == title)
        .map(|track| track.id)
        .expect("the title is in the library")
}

async fn album_id(library: &LibraryRepo, title: &str) -> AlbumId {
    let page = library
        .albums(AlbumFilter::All, AlbumSort::default(), 0, 50)
        .await
        .expect("the albums");
    page.items
        .into_iter()
        .find(|album| album.title == title)
        .map(|album| album.id)
        .expect("the album is in the library")
}

async fn artist_id(library: &LibraryRepo, name: &str) -> ArtistId {
    let page = library.artists(0, 50).await.expect("the artists");
    page.items
        .into_iter()
        .find(|artist| artist.name == name)
        .map(|artist| artist.id)
        .expect("the artist is in the library")
}

#[tokio::test]
async fn saves_a_found_cover_for_album_songs_and_artist() {
    let (db, library, media) = open().await;
    seed(
        &db,
        &library,
        vec![
            keyed("one.flac", "First Song", "Artist", Some("Album"), None),
            keyed("two.flac", "Second Song", "Artist", Some("Album"), None),
        ],
    )
    .await;
    let key = album_key("Album", "Artist");
    let missing = media.albums_without_cover(NOW).await.expect("the list");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].match_key, key);
    assert_eq!(missing[0].artist, "Artist");
    assert_eq!(missing[0].album_title, "Album");
    assert_eq!(missing[0].title, "");
    assert_eq!(missing[0].year, Some(2016));
    assert_eq!(missing[0].mbid.as_deref(), Some("mbid-album"));
    assert_eq!(missing[0].duration_ms, None);

    let cover = media
        .save_found_cover(&key, "https://img.example/cover.jpg", NOW)
        .await
        .expect("the cover is saved");
    let found = media.found_cover(&key).await.expect("the row").expect("found");
    assert_eq!(found.cover, Some(cover));
    assert_eq!(found.url.as_deref(), Some("https://img.example/cover.jpg"));
    assert_eq!(found.searched_at, NOW);
    assert!(media.albums_without_cover(NOW).await.expect("the list").is_empty());

    let album = album_id(&library, "Album").await;
    assert_eq!(library.album(album).await.expect("the album").album.cover, Some(cover));
    let first = track_id(&library, "First Song").await;
    let second = track_id(&library, "Second Song").await;
    assert_eq!(library.track(first).await.expect("the song").cover, Some(cover));
    assert_eq!(library.track(second).await.expect("the song").cover, Some(cover));
    let artist = artist_id(&library, "Artist").await;
    assert_eq!(
        library.artist(artist).await.expect("the artist").artist.cover,
        Some(cover)
    );

    // A second link for the same key replaces the first, and the unused cover row goes.
    let replacement = media
        .save_found_cover(&key, "https://img.example/second.jpg", NOW + 1)
        .await
        .expect("the replacement");
    assert_ne!(replacement, cover);
    let found = media.found_cover(&key).await.expect("the row").expect("found");
    assert_eq!(found.cover, Some(replacement));
    assert_eq!(found.url.as_deref(), Some("https://img.example/second.jpg"));
    let rows: i64 = db
        .read(|conn| {
            conn.query_row("SELECT count(*) FROM covers WHERE source_id IS NULL", [], |row| {
                row.get(0)
            })
        })
        .await
        .expect("the count");
    assert_eq!(rows, 1);

    // The same picture found for another album shares its cover row.
    seed(
        &db,
        &library,
        vec![keyed("other.flac", "Other", "Artist", Some("Other Album"), None)],
    )
    .await;
    let other = album_key("Other Album", "Artist");
    let shared = media
        .save_found_cover(&other, "https://img.example/second.jpg", NOW + 2)
        .await
        .expect("the second album");
    assert_eq!(shared, replacement);
    let rows: i64 = db
        .read(|conn| {
            conn.query_row("SELECT count(*) FROM covers WHERE source_id IS NULL", [], |row| {
                row.get(0)
            })
        })
        .await
        .expect("the count");
    assert_eq!(rows, 1);
}

#[tokio::test]
async fn albumless_song_uses_artist_and_title() {
    let (db, library, media) = open().await;
    seed(
        &db,
        &library,
        vec![keyed("single.flac", "Only Song", "Singer", None, None)],
    )
    .await;
    let missing = media.albums_without_cover(NOW).await.expect("the list");
    assert_eq!(missing.len(), 1);
    assert_eq!(missing[0].match_key, "song:only song|singer");
    assert_eq!(missing[0].album, None);
    assert_eq!(missing[0].title, "Only Song");
    assert_eq!(missing[0].artist, "Singer");
    assert_eq!(missing[0].duration_ms, Some(200_000));
    let cover = media
        .save_found_cover(&missing[0].match_key, "https://img.example/single.jpg", NOW)
        .await
        .expect("the cover");
    let track = track_id(&library, "Only Song").await;
    assert_eq!(library.track(track).await.expect("the song").cover, Some(cover));
    assert!(media.albums_without_cover(NOW).await.expect("the list").is_empty());
}

#[tokio::test]
async fn asked_once() {
    let (db, library, media) = open().await;
    seed(
        &db,
        &library,
        vec![keyed("one.flac", "Song", "Artist", Some("Album"), None)],
    )
    .await;
    let key = album_key("Album", "Artist");

    media.mark_cover_not_found(&key, NOW).await.expect("the miss is saved");
    let found = media.found_cover(&key).await.expect("the row").expect("remembered");
    assert_eq!(found.cover, None);
    assert_eq!(found.url, None);
    assert_eq!(found.searched_at, NOW);

    assert!(
        media
            .albums_without_cover(NOW + FOUND_COVER_TTL_MS - 1)
            .await
            .expect("the list")
            .is_empty(),
        "a miss is kept for 30 days"
    );
    let again = media
        .albums_without_cover(NOW + FOUND_COVER_TTL_MS)
        .await
        .expect("the list");
    assert_eq!(again.len(), 1, "after 30 days it is looked up again");
    assert_eq!(again[0].match_key, key);

    // A miss never overwrites a found cover.
    let cover = media
        .save_found_cover(&key, "https://img.example/cover.jpg", NOW + 10)
        .await
        .expect("the cover");
    media
        .mark_cover_not_found(&key, NOW + 20)
        .await
        .expect("the second miss");
    let found = media.found_cover(&key).await.expect("the row").expect("found");
    assert_eq!(found.cover, Some(cover));
    assert_eq!(found.searched_at, NOW + 10);
    assert!(
        media
            .albums_without_cover(NOW + FOUND_COVER_TTL_MS * 2)
            .await
            .expect("the list")
            .is_empty()
    );
}

#[tokio::test]
async fn own_cover_wins() {
    let (db, library, media) = open().await;
    let source = seed(
        &db,
        &library,
        vec![keyed("one.flac", "Song", "Artist", Some("Album"), None)],
    )
    .await;
    let key = album_key("Album", "Artist");
    let track = track_id(&library, "Song").await;
    assert_eq!(library.track(track).await.expect("the song").cover, None);

    let found = media
        .save_found_cover(&key, "https://img.example/found.jpg", NOW)
        .await
        .expect("the found cover");
    assert_eq!(library.track(track).await.expect("the song").cover, Some(found));

    library
        .upsert(
            source,
            vec![keyed("one.flac", "Song", "Artist", Some("Album"), Some("own-key"))],
        )
        .await
        .expect("a scan with an own cover");
    let own = library
        .track(track)
        .await
        .expect("the song")
        .cover
        .expect("the own cover is shown");
    assert_ne!(own, found, "the cover from the source replaces the found one");
    let album = album_id(&library, "Album").await;
    assert_eq!(library.album(album).await.expect("the album").album.cover, Some(own));

    library
        .upsert(source, vec![keyed("one.flac", "Song", "Artist", Some("Album"), None)])
        .await
        .expect("a scan without a cover");
    assert_eq!(
        library.track(track).await.expect("the song").cover,
        Some(found),
        "a rescan without a cover keeps the found one"
    );

    library
        .upsert(
            source,
            vec![keyed("one.flac", "Song", "Artist", Some("Album"), Some("own-key"))],
        )
        .await
        .expect("a scan with the own cover again");
    assert_eq!(library.track(track).await.expect("the song").cover, Some(own));
}

#[tokio::test]
async fn own_cover_from_the_start_hides_the_album_from_the_search() {
    let (db, library, media) = open().await;
    seed(
        &db,
        &library,
        vec![keyed("one.flac", "Song", "Artist", Some("Album"), Some("own-key"))],
    )
    .await;
    assert!(
        media.albums_without_cover(NOW).await.expect("the list").is_empty(),
        "an album that already shows its own cover needs no search"
    );
}

#[tokio::test]
async fn forgetting_a_found_cover_clears_the_song_and_asks_again() {
    let (db, library, media) = open().await;
    seed(
        &db,
        &library,
        vec![keyed("one.flac", "Song", "Artist", Some("Album"), None)],
    )
    .await;
    let key = album_key("Album", "Artist");
    let track = track_id(&library, "Song").await;
    let cover = media
        .save_found_cover(&key, "https://img.example/dead.jpg", NOW)
        .await
        .expect("the found cover");
    assert_eq!(library.track(track).await.expect("the song").cover, Some(cover));

    media.forget_found_cover(&key).await.expect("it is forgotten");
    assert!(media.found_cover(&key).await.expect("the row").is_none());
    assert_eq!(library.track(track).await.expect("the song").cover, None);
    let album = album_id(&library, "Album").await;
    assert_eq!(library.album(album).await.expect("the album").album.cover, None);
    let artist = artist_id(&library, "Artist").await;
    assert_eq!(library.artist(artist).await.expect("the artist").artist.cover, None);
    let rows: i64 = db
        .read(move |conn| conn.query_row("SELECT count(*) FROM covers WHERE id = ?1", [cover.0], |row| row.get(0)))
        .await
        .expect("the count");
    assert_eq!(rows, 0, "the dead cover row is gone");
    let again = media.albums_without_cover(NOW).await.expect("the list");
    assert_eq!(again.len(), 1, "the album is looked up again");
    assert_eq!(again[0].match_key, key);
}

#[tokio::test]
async fn invalid_links_are_refused() {
    let (db, library, media) = open().await;
    seed(
        &db,
        &library,
        vec![keyed("one.flac", "Song", "Artist", Some("Album"), None)],
    )
    .await;
    let key = album_key("Album", "Artist");
    let error = media
        .save_found_cover(&key, "http://img.example/plain.jpg", NOW)
        .await
        .expect_err("http is not accepted");
    assert_eq!(error.code, au_contracts::error::ErrorCode::InvalidInput);
    assert!(media.found_cover(&key).await.expect("the row").is_none());
}
