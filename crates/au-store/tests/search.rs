//! Searching a large generated library with the added fixtures.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::ids::TrackId;
use au_contracts::rt::Runtime;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::search::SearchRepo;
use au_testkit::FakeRuntime;
use rusqlite::{OptionalExtension, Transaction};
use tokio::sync::OnceCell;
use web_time::{Duration, Instant};

#[path = "support/budget.rs"]
mod budget;

async fn open_memory() -> Db {
    let runtime: Arc<dyn Runtime> = FakeRuntime::new();
    Db::open(
        DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        },
        runtime,
    )
    .await
    .unwrap()
}

fn generated_tracks() -> i64 {
    if cfg!(debug_assertions) { 5_000 } else { 50_000 }
}

struct Fixture {
    repo: SearchRepo,
}

async fn fixture() -> &'static Fixture {
    static FIXTURE: OnceCell<Fixture> = OnceCell::const_new();
    FIXTURE
        .get_or_init(|| async {
            let repo = seeded_repo(generated_tracks()).await;
            repo.warm().await.unwrap();
            Fixture { repo }
        })
        .await
}

async fn seeded_repo(generated: i64) -> SearchRepo {
    let db = open_memory().await;
    seed(&db, generated).await;
    SearchRepo::new(db)
}

async fn seed(db: &Db, generated: i64) {
    db.write("seed-search", move |tx| seed_tx(tx, generated)).await.unwrap();
}

fn ensure_artist(tx: &Transaction<'_>, name: &str, key: &str) -> rusqlite::Result<i64> {
    if let Some(id) = tx
        .query_row("SELECT id FROM artists WHERE match_key = ?1", [key], |row| row.get(0))
        .optional()?
    {
        return Ok(id);
    }
    tx.execute(
        "INSERT INTO artists(name, sort_name, match_key) VALUES (?1, ?2, ?3)",
        rusqlite::params![name, name, key],
    )?;
    Ok(tx.last_insert_rowid())
}

fn ensure_album(tx: &Transaction<'_>, title: &str, key: &str, artist: i64) -> rusqlite::Result<i64> {
    if let Some(id) = tx
        .query_row("SELECT id FROM albums WHERE match_key = ?1", [key], |row| row.get(0))
        .optional()?
    {
        return Ok(id);
    }
    tx.execute(
        "INSERT INTO albums(title, sort_title, artist_id, year, match_key, added_at) VALUES (?1, ?2, ?3, 2020, ?4, 0)",
        rusqlite::params![title, title, artist, key],
    )?;
    Ok(tx.last_insert_rowid())
}

#[allow(clippy::too_many_arguments)]
fn add_track(
    tx: &Transaction<'_>,
    source: i64,
    artist_id: i64,
    artist_name: &str,
    album: Option<(i64, &str)>,
    title: &str,
    reading: &str,
    genres: &str,
    duration_ms: i64,
    hidden: bool,
) -> rusqlite::Result<i64> {
    let album_id = album.map(|(id, _)| id);
    let album_title = album.map(|(_, title)| title).unwrap_or("");
    let hidden_flag: i64 = if hidden { 1 } else { 0 };
    tx.execute(
        "INSERT INTO tracks(title, sort_title, reading, album_id, duration_ms, year, match_key, added_at, hidden) \
         VALUES (?1, ?2, ?3, ?4, ?5, 2020, ?6, 0, ?7)",
        rusqlite::params![
            title,
            title,
            reading,
            album_id,
            duration_ms,
            format!("{title}|{artist_id}"),
            hidden_flag
        ],
    )?;
    let track_id = tx.last_insert_rowid();
    tx.execute(
        "INSERT INTO track_versions(track_id, source_id, item, title, album_id, disc_no, track_no, year, duration_ms, meta_json, codec, joined) \
         VALUES (?1, ?2, ?3, ?4, ?5, 1, 1, 2020, ?6, '{}', 'flac', 1)",
        rusqlite::params![track_id, source, format!("fixture-{track_id}"), title, album_id, duration_ms],
    )?;
    tx.execute(
        "INSERT INTO track_artists(track_id, position, artist_id) VALUES (?1, 0, ?2)",
        rusqlite::params![track_id, artist_id],
    )?;
    tx.execute(
        "INSERT INTO tracks_fts(rowid, title, artists, album, genres, reading) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        rusqlite::params![track_id, title, artist_name, album_title, genres, reading],
    )?;
    Ok(track_id)
}

fn seed_tx(tx: &Transaction<'_>, generated: i64) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO sources(kind, name, created_at) VALUES ('local', 'Fixture Library', 0)",
        [],
    )?;
    let source = tx.last_insert_rowid();

    let yoasobi = ensure_artist(tx, "YOASOBI", "yoasobi")?;
    let night = ensure_album(tx, "Night Stories", "night-stories|yoasobi", yoasobi)?;
    add_track(
        tx,
        source,
        yoasobi,
        "YOASOBI",
        Some((night, "Night Stories")),
        "夜に駆ける",
        "yoru ni kakeru yoasobi",
        "Pop",
        261_000,
        false,
    )?;

    let bjork = ensure_artist(tx, "Björk", "bjork")?;
    let glacier = ensure_album(tx, "Glacier", "glacier|bjork", bjork)?;
    add_track(
        tx,
        source,
        bjork,
        "Björk",
        Some((glacier, "Glacier")),
        "Jóga",
        "",
        "Alternative",
        302_000,
        false,
    )?;

    let radiohead = ensure_artist(tx, "Radiohead", "radiohead")?;
    let grounds = ensure_album(tx, "Testing Grounds", "testing-grounds|radiohead", radiohead)?;
    add_track(
        tx,
        source,
        radiohead,
        "Radiohead",
        Some((grounds, "Testing Grounds")),
        "Search Fixture",
        "",
        "Rock",
        200_000,
        false,
    )?;
    add_track(
        tx,
        source,
        radiohead,
        "Radiohead",
        Some((grounds, "Testing Grounds")),
        "Hidden One",
        "",
        "Rock",
        200_000,
        true,
    )?;

    let chorus = ensure_artist(tx, "Chorus Fixture", "chorus-fixture")?;
    let setlist = ensure_album(tx, "Setlist", "setlist|chorus-fixture", chorus)?;
    add_track(
        tx,
        source,
        chorus,
        "Chorus Fixture",
        Some((setlist, "Setlist")),
        "One",
        "",
        "Pop",
        180_000,
        false,
    )?;
    add_track(
        tx,
        source,
        chorus,
        "Chorus Fixture",
        Some((setlist, "Setlist")),
        "One More Time",
        "",
        "Pop",
        210_000,
        false,
    )?;

    let ships = ensure_artist(tx, "Ships Fixture", "ships-fixture")?;
    let sea = ensure_album(tx, "Night Sea", "night-sea|ships-fixture", ships)?;
    let harbor = add_track(
        tx,
        source,
        ships,
        "Ships Fixture",
        Some((sea, "Night Sea")),
        "Harbor Song",
        "",
        "Folk",
        190_000,
        false,
    )?;
    let body = "[00:00.00]made up opening line\n[00:12.34]zephyr lantern in the harbor\n[00:24.50]made up closing line";
    let lines = "0\tmade up opening line\n12340\tzephyr lantern in the harbor\n24500\tmade up closing line\n";
    tx.execute(
        "INSERT INTO lyrics(track_id, origin, lang, format, body, lines, chosen, offset_ms, fetched_at) \
         VALUES (?1, 'lrclib', 'en', 'lrc', ?2, ?3, 1, 0, 1)",
        rusqlite::params![harbor, body, lines],
    )?;
    tx.execute(
        "INSERT INTO lyrics_fts(rowid, body) VALUES (?1, ?2)",
        rusqlite::params![
            harbor,
            "made up opening line\nzephyr lantern in the harbor\nmade up closing line"
        ],
    )?;

    const ARTIST_COUNT: i64 = 500;
    const ALBUM_COUNT: i64 = 1_000;
    let mut artists = Vec::with_capacity(ARTIST_COUNT as usize);
    for index in 0..ARTIST_COUNT {
        let name = format!("Fixture Artist {index:03}");
        let key = format!("fixture-artist-{index}");
        tx.execute(
            "INSERT INTO artists(name, sort_name, match_key) VALUES (?1, ?2, ?3)",
            rusqlite::params![name, name, key],
        )?;
        artists.push((tx.last_insert_rowid(), name));
    }
    let mut albums = Vec::with_capacity(ALBUM_COUNT as usize);
    for index in 0..ALBUM_COUNT {
        let artist_id = artists[(index % ARTIST_COUNT) as usize].0;
        let title = format!("Fixture Album {index:04}");
        let key = format!("fixture-album-{index}");
        tx.execute(
            "INSERT INTO albums(title, sort_title, artist_id, year, match_key, added_at) VALUES (?1, ?2, ?3, 2020, ?4, 0)",
            rusqlite::params![title, title, artist_id, key],
        )?;
        albums.push((tx.last_insert_rowid(), title));
    }

    let mut insert_track = tx.prepare(
        "INSERT INTO tracks(title, sort_title, album_id, duration_ms, year, match_key, added_at) \
         VALUES (?1, ?2, ?3, ?4, 2020, ?5, 0)",
    )?;
    let mut insert_version = tx.prepare(
        "INSERT INTO track_versions(track_id, source_id, item, title, album_id, disc_no, track_no, year, duration_ms, meta_json, codec, joined) \
         VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, 2020, ?7, '{}', 'flac', 1)",
    )?;
    let mut insert_artist =
        tx.prepare("INSERT INTO track_artists(track_id, position, artist_id) VALUES (?1, 0, ?2)")?;
    let mut insert_state = tx.prepare("INSERT INTO track_state(track_id, liked, play_count) VALUES (?1, ?2, ?3)")?;
    let mut insert_fts = tx.prepare(
        "INSERT INTO tracks_fts(rowid, title, artists, album, genres, reading) VALUES (?1, ?2, ?3, ?4, '', '')",
    )?;
    for index in 0..generated {
        let artist = &artists[(index % ARTIST_COUNT) as usize];
        let album = &albums[(index % ALBUM_COUNT) as usize];
        let title = format!("Generated Track {index:05}");
        let duration = 150_000 + (index % 120) * 1_000;
        let track_no = (index % 30) + 1;
        insert_track.execute(rusqlite::params![
            &title,
            &title,
            album.0,
            duration,
            format!("generated-{index}")
        ])?;
        let track_id = tx.last_insert_rowid();
        insert_version.execute(rusqlite::params![
            track_id,
            source,
            format!("fixture-{track_id}"),
            &title,
            album.0,
            track_no,
            duration
        ])?;
        insert_artist.execute(rusqlite::params![track_id, artist.0])?;
        let liked: i64 = if index % 97 == 0 { 1 } else { 0 };
        insert_state.execute(rusqlite::params![track_id, liked, index % 10])?;
        insert_fts.execute(rusqlite::params![track_id, &title, &artist.1, &album.1])?;
    }
    Ok(())
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn prefix_and_any_order() {
    let repo = &fixture().await.repo;
    let hits = repo.search("kakeru yoa", 20).await.unwrap();
    let found = hits
        .tracks
        .iter()
        .find(|track| track.title == "夜に駆ける")
        .expect("夜に駆ける is found by its reading");
    assert!(found.artists.iter().any(|artist| artist.name == "YOASOBI"));
    assert_eq!(
        hits.tracks.first().map(|track| track.title.as_str()),
        Some("夜に駆ける")
    );
    let middle = repo.search("駆ける", 20).await.unwrap();
    assert!(
        middle.tracks.iter().any(|track| track.title == "夜に駆ける"),
        "stage two finds the middle of a CJK run"
    );
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn accents_do_not_matter() {
    let repo = &fixture().await.repo;
    let hits = repo.search("bjork joga", 20).await.unwrap();
    assert_eq!(hits.tracks.first().map(|track| track.title.as_str()), Some("Jóga"));
    assert_eq!(
        hits.tracks[0].artists.first().map(|artist| artist.name.as_str()),
        Some("Björk")
    );
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn typo_is_forgiven() {
    let repo = &fixture().await.repo;
    for typo in ["radiohaed", "radiohed", "radioheead", "radioheag", "ardiohead"] {
        let hits = repo.search(typo, 20).await.unwrap();
        assert_eq!(
            hits.artists.first().map(|artist| artist.name.as_str()),
            Some("Radiohead"),
            "typo {typo} ranks Radiohead first among artists"
        );
    }
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn exact_title_wins() {
    let repo = &fixture().await.repo;
    let hits = repo.search("one", 20).await.unwrap();
    let one = hits
        .tracks
        .iter()
        .position(|track| track.title == "One")
        .expect("One is found");
    let more = hits
        .tracks
        .iter()
        .position(|track| track.title == "One More Time")
        .expect("One More Time is found");
    assert!(one < more, "One ranks above One More Time");
    assert!(
        hits.tracks.iter().all(|track| track.title != "Hidden One"),
        "hidden songs are not searched"
    );
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn lyrics_line_is_found() {
    let repo = &fixture().await.repo;
    let hits = repo.search("zephyr lantern", 20).await.unwrap();
    assert_eq!(hits.lyrics.len(), 1);
    let hit = &hits.lyrics[0];
    assert_eq!(hit.track.title, "Harbor Song");
    assert_eq!(hit.line, "zephyr lantern in the harbor");
    assert_eq!(hit.start_ms, Some(12_340));
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn odd_input_is_safe() {
    let repo = &fixture().await.repo;
    let inputs = [
        String::new(),
        "x".repeat(5_000),
        "\"".to_owned(),
        "*".to_owned(),
        "NEAR(".to_owned(),
        "🎵🎶😀".to_owned(),
    ];
    for input in inputs {
        let hits = repo.search(&input, 20).await.unwrap();
        if input.is_empty() || matches!(input.as_str(), "\"" | "*" | "🎵🎶😀") {
            assert!(
                hits.tracks.is_empty()
                    && hits.albums.is_empty()
                    && hits.artists.is_empty()
                    && hits.playlists.is_empty()
                    && hits.lyrics.is_empty(),
                "odd input {input:?} finds nothing"
            );
        }
    }
    let none = repo.search("one", 0).await.unwrap();
    assert!(none.tracks.is_empty());
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn meets_budget() {
    let count = budget::generated_count();
    let repo = seeded_repo(count as i64).await;
    let last = format!("Generated Track {:05}", count - 1);
    let start = Instant::now();
    let cold = repo.search(&last, 20).await.unwrap();
    let cold_time = start.elapsed();
    assert_eq!(cold.tracks.first().map(|t| &t.title), Some(&last));
    let start = Instant::now();
    repo.warm().await.unwrap();
    eprintln!(
        "search generated={count} cold_last={cold_time:?} warm_index={:?}",
        start.elapsed()
    );
    let warm = repo.search(&last, 20).await.unwrap();
    assert_eq!(warm.tracks.first().map(|t| &t.title), Some(&last));

    let base = [
        "one",
        "generated",
        "generated track",
        "fixture",
        "fixture artist",
        "radiohead",
        "radiohaed",
        "bjork joga",
        "kakeru yoa",
        "夜に駆ける",
        "駆ける",
        "zephyr lantern",
        "track 0042",
        "artist 012",
        "album 0007",
        "zzzznotfound",
        "a",
    ];
    let mut times = Vec::with_capacity(200);
    for query in base.into_iter().cycle().take(200) {
        let started = Instant::now();
        let hits = repo.search(query, 20).await.unwrap();
        times.push((started.elapsed(), query));
        assert!(hits.tracks.len() <= 20, "too many tracks for {query}");
        match query {
            "generated track" => assert_eq!(hits.tracks.len(), 20),
            "radiohaed" => assert_eq!(hits.artists.first().map(|a| a.name.as_str()), Some("Radiohead")),
            "kakeru yoa" => assert_eq!(hits.tracks.first().map(|t| t.title.as_str()), Some("夜に駆ける")),
            "zephyr lantern" => assert_eq!(hits.lyrics.len(), 1),
            _ => {}
        }
    }
    for query in base {
        let worst = times
            .iter()
            .filter(|(_, other)| *other == query)
            .map(|t| t.0)
            .max()
            .unwrap();
        eprintln!("{query}: worst {worst:?}");
    }
    let p95 = budget::report("warm search", &mut times);
    assert!(
        cfg!(debug_assertions) || p95 < Duration::from_millis(16),
        "search p95={p95:?}"
    );
}

#[cfg_attr(not(target_family = "wasm"), tokio::test)]
pub async fn warm_and_reindex_keep_the_list_current() {
    let db = open_memory().await;
    seed(&db, 0).await;
    let repo = SearchRepo::new(db.clone());

    let cold = repo.search("one", 20).await.unwrap();
    assert!(cold.tracks.iter().any(|track| track.title == "One"));
    let cold_typo = repo.search("radiohaed", 20).await.unwrap();
    assert!(cold_typo.artists.is_empty(), "typos wait for the warm list");

    repo.warm().await.unwrap();
    let warm_typo = repo.search("radiohaed", 20).await.unwrap();
    assert_eq!(
        warm_typo.artists.first().map(|artist| artist.name.as_str()),
        Some("Radiohead")
    );

    let radiohead_track: i64 = db
        .read(|conn| {
            conn.query_row("SELECT id FROM tracks WHERE title = 'Search Fixture'", [], |row| {
                row.get(0)
            })
        })
        .await
        .unwrap();
    db.write::<()>("hide", move |tx| {
        tx.execute("UPDATE tracks SET hidden = 1 WHERE id = ?1", [radiohead_track])?;
        Ok(())
    })
    .await
    .unwrap();
    repo.reindex(vec![TrackId(radiohead_track)]).await.unwrap();
    let hidden_typo = repo.search("radiohaed", 20).await.unwrap();
    assert!(hidden_typo.artists.is_empty());
    let hidden_track = repo.search("radiohead", 20).await.unwrap();
    assert!(hidden_track.tracks.is_empty());

    db.write::<()>("show", move |tx| {
        tx.execute("UPDATE tracks SET hidden = 0 WHERE id = ?1", [radiohead_track])?;
        Ok(())
    })
    .await
    .unwrap();
    repo.reindex(vec![TrackId(radiohead_track)]).await.unwrap();
    let back = repo.search("radiohead", 20).await.unwrap();
    assert!(back.tracks.iter().any(|track| track.title == "Search Fixture"));
}

#[tokio::test]
async fn cold_search_finds_a_short_title_beyond_the_first_batch() {
    let db = open_memory().await;
    db.write("seed-late-title", |tx| {
        seed_tx(tx, 100)?;
        let source = tx.query_row("SELECT id FROM sources LIMIT 1", [], |row| row.get(0))?;
        let artist = ensure_artist(tx, "Solo", "solo")?;
        add_track(tx, source, artist, "Solo", None, "Generated", "", "", 120_000, false)?;
        Ok(())
    })
    .await
    .unwrap();
    let hits = SearchRepo::new(db).search("generated", 1).await.unwrap();
    assert_eq!(hits.tracks.first().map(|track| track.title.as_str()), Some("Generated"));
}
