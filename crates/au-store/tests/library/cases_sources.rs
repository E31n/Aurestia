//! Disabled sources and switching between the versions a song has.

use au_contracts::engine::{AlbumFilter, AlbumSort, AlbumSortKey, SettingKey, TrackFilter, TrackSort, TrackSortKey};
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack};
use au_contracts::model::{AlbumRef, AudioFormat, Availability, Codec, ReplayGain};
use rusqlite::types::Value;

use super::harness;

#[tokio::test]
async fn selecting_libraries_keeps_favorites_and_downloads_and_limits_artist_lookups() {
    let (db, repo) = harness::open().await;
    let sources = au_store::sources::SourceRepo::new(db.clone());
    let media = au_store::media::MediaRepo::new(db.clone());
    let source = harness::add_source(&db, "A", "subsonic").await;
    let other = harness::add_source(&db, "B", "jellyfin").await;
    for item in ["hidden", "kept", "offline", "present"] {
        harness::upsert(
            &db,
            &repo,
            source,
            crate::song_args!(
                item,
                item,
                item,
                120_000,
                None,
                None,
                None,
                &[("Artist", "artist")],
                &[],
                None,
                "flac",
                "",
                0
            ),
        )
        .await;
    }
    let favorite = harness::track_of(&db, source, "kept").await;
    harness::like(&db, favorite).await;
    let download = harness::version_of(&db, source, "offline").await;
    harness::download(&db, download, "done").await;
    harness::missing(&repo, source, &["offline"], 5).await;
    let artist = media.artist_credits(source).await.unwrap()[0].0;
    let mut cfg = sources.get(source).await.unwrap().config;
    cfg.options = serde_json::json!({"libraryIds":["one"]});
    sources.update(cfg).await.unwrap();
    assert_eq!(media.artist_credit(source, artist).await.unwrap(), None);
    harness::missing(&repo, source, &["hidden", "kept", "offline"], 10).await;
    sources
        .scanned(
            source,
            Some(au_contracts::provider::SyncCursor("folders-v1".into())),
            15,
        )
        .await
        .unwrap();
    assert!(harness::find(&db, "hidden").await.is_empty());
    assert_eq!(harness::find(&db, "kept").await, vec![favorite]);
    assert_eq!(
        media.artist_credit(source, artist).await.unwrap().as_deref(),
        Some("Artist")
    );
    assert_eq!(media.artist_credit(other, artist).await.unwrap(), None);
    harness::missing(&repo, source, &["offline"], 20).await;
    repo.expire(100).await.unwrap();
    assert_eq!(harness::version_of(&db, source, "offline").await, download);
    assert_eq!(
        harness::scalar(&db, "SELECT count(*) FROM downloads WHERE state='done'", vec![]).await,
        1
    );
}

fn custom_track(
    args: harness::Args<'_>,
    album: Option<KeyedAlbum>,
    year: Option<u16>,
    cover_key: Option<&str>,
    gain: ReplayGain,
    format: AudioFormat,
) -> KeyedTrack {
    let mut track = harness::keyed(&args);
    track.album = album;
    track.remote.year = year;
    track.remote.cover_key = cover_key.map(str::to_owned);
    track.remote.gain = gain;
    track.remote.format = format;
    track
}

pub async fn disabled_source_hides_and_returns() {
    let (db, repo) = harness::open().await;
    let settings = au_store::settings::SettingsRepo::new(db.clone());
    settings
        .set(SettingKey::LibraryKeepWhenOff, false.into())
        .await
        .unwrap();
    let source = harness::add_source(&db, "A", "local").await;
    let mut one = harness::keyed(&crate::song_args!(
        "one",
        "Zephyr",
        "zephyr|a",
        120_000,
        Some("Hidden Album"),
        Some(1),
        Some(1),
        &[("Artist", "artist")],
        &["Rock"],
        None,
        "flac",
        "",
        0
    ));
    one.remote.path = Some("A/one.flac".to_owned());
    let mut two = harness::keyed(&crate::song_args!(
        "two",
        "Breeze",
        "breeze|a",
        180_000,
        Some("Hidden Album"),
        Some(1),
        Some(2),
        &[("Artist", "artist")],
        &["Rock"],
        None,
        "flac",
        "",
        0
    ));
    two.remote.path = Some("A/two.flac".to_owned());
    repo.upsert(source, vec![one, two]).await.unwrap();
    let t1 = harness::track_of(&db, source, "one").await;
    let t2 = harness::track_of(&db, source, "two").await;
    harness::like(&db, t1).await;
    assert_eq!(harness::find(&db, "zephyr").await, vec![t1]);
    let before = repo.counts().await.unwrap();
    assert_eq!(before.tracks, 2);
    assert_eq!(before.albums, 1);
    assert_eq!(before.artists, 1);
    assert_eq!(before.total_ms, 300_000);
    assert_eq!(
        repo.folder(source, "A".to_owned(), 0, 50).await.unwrap().tracks.total,
        2
    );

    repo.set_enabled(source, false).await.unwrap();
    let all = repo
        .tracks(
            TrackFilter::All,
            TrackSort {
                by: TrackSortKey::Title,
                descending: false,
            },
            0,
            50,
        )
        .await
        .unwrap();
    assert_eq!(all.total, 0, "hidden tracks are in no list");
    assert!(all.items.is_empty());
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
    assert_eq!(albums.total, 0, "hidden tracks are in no album list");
    assert_eq!(repo.artists(0, 50).await.unwrap().total, 0);
    let counts = repo.counts().await.unwrap();
    assert_eq!(counts.tracks, 0);
    assert_eq!(counts.albums, 0);
    assert_eq!(counts.artists, 0);
    assert_eq!(counts.total_ms, 0);
    assert_eq!(counts.analysed, 0);
    assert_eq!(
        repo.folder(source, "A".to_owned(), 0, 50).await.unwrap().tracks.total,
        0
    );
    assert!(harness::find(&db, "zephyr").await.is_empty());
    let hidden = repo.track(t1).await.unwrap();
    assert!(hidden.versions.is_empty());
    assert!(hidden.state.liked, "the like stays while hidden");
    assert_eq!(repo.track(t1).await.unwrap().id, t1);
    assert_eq!(repo.track(t2).await.unwrap().id, t2);

    repo.set_enabled(source, true).await.unwrap();
    let after = repo
        .tracks(
            TrackFilter::All,
            TrackSort {
                by: TrackSortKey::Title,
                descending: false,
            },
            0,
            50,
        )
        .await
        .unwrap();
    assert_eq!(after.total, 2);
    let counts = repo.counts().await.unwrap();
    assert_eq!(counts.tracks, 2);
    assert_eq!(counts.albums, 1);
    assert_eq!(counts.artists, 1);
    assert_eq!(counts.total_ms, 300_000);
    assert_eq!(
        repo.folder(source, "A".to_owned(), 0, 50).await.unwrap().tracks.total,
        2
    );
    assert_eq!(harness::find(&db, "zephyr").await, vec![t1]);
    let back = repo.track(t1).await.unwrap();
    assert_eq!(back.versions.len(), 1);
    assert!(back.state.liked, "enabling brings likes back");
}

pub async fn next_source_speaks_for_itself() {
    let (db, repo) = harness::open().await;
    let local = harness::add_source(&db, "A", "local").await;
    let server = harness::add_source(&db, "B", "subsonic").await;
    let gain_a = ReplayGain {
        track_db: Some(-7.5),
        track_peak: Some(0.9),
        album_db: Some(-6.0),
        album_peak: Some(0.8),
    };
    let gain_b = ReplayGain {
        track_db: Some(-5.0),
        track_peak: Some(0.7),
        album_db: Some(-4.5),
        album_peak: Some(0.6),
    };
    let format_a = AudioFormat {
        codec: Codec::Flac,
        sample_rate_hz: Some(96_000),
        bit_depth: Some(24),
        channels: Some(2),
        bitrate_kbps: None,
    };
    let format_b = AudioFormat {
        codec: Codec::Mp3,
        sample_rate_hz: Some(44_100),
        bit_depth: None,
        channels: Some(2),
        bitrate_kbps: Some(320),
    };
    let args_a = crate::song_args!(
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
        100
    );
    let mut track_a = custom_track(
        args_a,
        Some(KeyedAlbum {
            title: "Deluxe".to_owned(),
            key: "deluxe|yoasobi".to_owned(),
            artist: Some(KeyedName {
                name: "Yoasobi".to_owned(),
                key: "yoasobi".to_owned(),
            }),
            compilation: false,
        }),
        Some(2020),
        Some("cover-a"),
        gain_a,
        format_a,
    );
    track_a.remote.album_artist = Some("Yoasobi".to_owned());
    track_a.remote.compilation = Some(false);
    track_a.remote.size_bytes = Some(123_456);
    track_a.remote.modified_at = Some(1000);
    track_a.remote.path = Some("Music/A/yoru.flac".to_owned());
    let args_b = crate::song_args!(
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
        200
    );
    let mut track_b = custom_track(
        args_b,
        Some(KeyedAlbum {
            title: "Original".to_owned(),
            key: "original|yoasobi".to_owned(),
            artist: Some(KeyedName {
                name: "YOASOBI".to_owned(),
                key: "y2".to_owned(),
            }),
            compilation: false,
        }),
        Some(2019),
        Some("cover-b"),
        gain_b,
        format_b,
    );
    track_b.remote.album_artist = Some("YOASOBI".to_owned());
    track_b.remote.compilation = Some(false);
    track_b.remote.size_bytes = Some(98_765);
    track_b.remote.modified_at = Some(2000);
    repo.upsert(local, vec![track_a]).await.unwrap();
    repo.upsert(server, vec![track_b]).await.unwrap();
    let track_id = harness::track_of(&db, local, "a1").await;
    let cover_a = harness::scalar(
        &db,
        "SELECT id FROM covers WHERE source_id = ?1 AND cover_key = 'cover-a'",
        vec![Value::Integer(local.0)],
    )
    .await;
    let cover_b = harness::scalar(
        &db,
        "SELECT id FROM covers WHERE source_id = ?1 AND cover_key = 'cover-b'",
        vec![Value::Integer(server.0)],
    )
    .await;
    assert_ne!(cover_a, cover_b);
    let original_album = harness::scalar(&db, "SELECT id FROM albums WHERE title = 'Original'", vec![]).await;
    let version_a = harness::version_of(&db, local, "a1").await;
    harness::download(&db, version_a, "done").await;
    let initial = repo.track(track_id).await.unwrap();
    assert_eq!(initial.title, "Yoru (Deluxe)");
    assert_eq!(initial.versions.len(), 2);
    assert_eq!(initial.versions[0].source, local);
    assert_eq!(initial.versions[0].gain, gain_a);
    assert_eq!(initial.versions[0].format, format_a);
    assert_eq!(initial.cover, Some(au_contracts::ids::CoverId(cover_a)));
    assert_eq!(initial.year, Some(2020));
    assert_eq!(
        initial
            .artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Yoasobi", "Guest"]
    );
    assert_eq!(initial.genres, vec!["J-Pop".to_owned()]);

    harness::switch(&db, &repo, local, false).await;
    let second = repo.track(track_id).await.unwrap();
    assert_eq!(second.title, "Yoru", "the other source speaks for itself");
    assert_eq!(
        second.album,
        Some(AlbumRef {
            id: au_contracts::ids::AlbumId(original_album),
            title: "Original".to_owned()
        })
    );
    assert_eq!(second.disc_no, Some(1));
    assert_eq!(second.track_no, Some(1));
    assert_eq!(second.duration_ms, 201_000);
    assert_eq!(second.year, Some(2019));
    assert_eq!(second.cover, Some(au_contracts::ids::CoverId(cover_b)));
    assert_eq!(
        second
            .artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>(),
        vec!["YOASOBI"]
    );
    assert_eq!(second.genres, vec!["Anime".to_owned()]);
    assert_eq!(
        second.versions.len(),
        1,
        "a disabled source's version does not count, even downloaded"
    );
    assert_eq!(second.versions[0].source, server);
    assert_eq!(second.versions[0].gain, gain_b);
    assert_eq!(second.versions[0].format, format_b);
    assert_eq!(second.versions[0].availability, Availability::Online);
    assert_eq!(harness::find(&db, "anime").await, vec![track_id]);
    assert_eq!(harness::find(&db, "original").await, vec![track_id]);
    assert!(harness::find(&db, "deluxe").await.is_empty());
    assert!(harness::find(&db, "guest").await.is_empty());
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
    assert_eq!(albums.total, 1);
    assert_eq!(albums.items[0].title, "Original");

    harness::switch(&db, &repo, local, true).await;
    let back = repo.track(track_id).await.unwrap();
    assert_eq!(back.title, "Yoru (Deluxe)");
    assert_eq!(back.album.as_ref().map(|album| album.title.as_str()), Some("Deluxe"));
    assert_eq!(
        back.artists
            .iter()
            .map(|artist| artist.name.as_str())
            .collect::<Vec<_>>(),
        vec!["Yoasobi", "Guest"]
    );
    assert_eq!(back.genres, vec!["J-Pop".to_owned()]);
    assert_eq!(back.cover, Some(au_contracts::ids::CoverId(cover_a)));
    assert_eq!(back.year, Some(2020));
    assert_eq!(back.versions.len(), 2);
    assert_eq!(back.versions[0].source, local);
    assert_eq!(back.versions[0].gain, gain_a);
    assert_eq!(harness::find(&db, "deluxe").await, vec![track_id]);
    assert!(harness::find(&db, "anime").await.is_empty());
}
