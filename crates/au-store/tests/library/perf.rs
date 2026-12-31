//! Paging stability, budgets and index plans on generated libraries.

use std::collections::BTreeSet;

use au_contracts::engine::{AlbumFilter, AlbumSort, TrackFilter, TrackSort, TrackSortKey};
use au_contracts::library::{KeyedAlbum, KeyedName, KeyedTrack};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use rusqlite::params_from_iter;
use rusqlite::types::Value;
use web_time::{Duration, Instant};

use super::harness;

#[path = "../support/budget.rs"]
mod budget;

fn keyed_from_remote(remote: au_contracts::provider::RemoteTrack) -> KeyedTrack {
    let artists: Vec<KeyedName> = remote
        .artists
        .iter()
        .map(|name| KeyedName {
            name: name.clone(),
            key: format!("artist|{}", name.to_lowercase()),
        })
        .collect();
    let album = remote.album.as_ref().map(|title| KeyedAlbum {
        title: title.clone(),
        key: format!("album|{title}"),
        artist: remote.album_artist.as_ref().map(|name| KeyedName {
            name: name.clone(),
            key: format!("artist|{}", name.to_lowercase()),
        }),
        compilation: remote.compilation.unwrap_or(false),
    });
    KeyedTrack {
        key: format!("track|{}", remote.item),
        sort_title: remote.title.to_lowercase(),
        artists,
        album,
        reading: String::new(),
        remote,
    }
}

pub(super) fn generated(count: usize) -> Vec<KeyedTrack> {
    au_testkit::library(7, count)
        .into_iter()
        .map(keyed_from_remote)
        .collect()
}

#[tokio::test]
async fn unchanged_batches_only_reload_returning_versions() {
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Local", "local").await;
    let tracks = generated(503);
    let items: Vec<_> = tracks.iter().map(|track| track.remote.item.clone()).collect();
    repo.upsert(source, tracks).await.unwrap();
    harness::missing(&repo, source, &[&items[0], &items[502]], 10).await;
    // Invalid UTF-8 in a present row would fail an unnecessary metadata read.
    harness::exec(
        &db,
        "UPDATE track_versions SET meta_json = CAST(x'ff' AS TEXT) WHERE item = ?1",
        vec![Value::Text(items[1].clone())],
    )
    .await;
    repo.unchanged(source, items).await.unwrap();
    assert_eq!(
        harness::scalar(
            &db,
            "SELECT count(*) FROM track_versions WHERE missing_since IS NOT NULL",
            vec![]
        )
        .await,
        0
    );
}

async fn vary_state(db: &Db) {
    harness::exec(
        db,
        "INSERT INTO track_state(track_id, liked, rating, play_count, last_played_at) \
         SELECT id, (id % 5 = 0), CASE WHEN id % 4 = 0 THEN 1 + (id % 5) ELSE NULL END, (id * 7) % 1000, \
         CASE WHEN id % 3 = 0 THEN 1767225600000 + id * 1000 ELSE NULL END FROM tracks",
        vec![],
    )
    .await;
}

const SORTS: [TrackSortKey; 8] = [
    TrackSortKey::Title,
    TrackSortKey::Artist,
    TrackSortKey::Album,
    TrackSortKey::Added,
    TrackSortKey::LastPlayed,
    TrackSortKey::PlayCount,
    TrackSortKey::Duration,
    TrackSortKey::Rating,
];

pub async fn paging_is_stable() {
    let count = if cfg!(debug_assertions) { 5_000 } else { 50_000 };
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Generated", "local").await;
    repo.upsert(source, generated(count)).await.unwrap();
    vary_state(&db).await;
    for by in SORTS {
        for descending in [false, true] {
            let mut offset = 0u32;
            let mut seen = BTreeSet::new();
            loop {
                let page = repo
                    .tracks(TrackFilter::All, TrackSort { by, descending }, offset, 200)
                    .await
                    .unwrap();
                assert_eq!(page.total as usize, count, "total for {by:?} desc={descending}");
                if page.items.is_empty() {
                    break;
                }
                for track in &page.items {
                    assert!(
                        seen.insert(track.id),
                        "id {} came twice for {by:?} desc={descending}",
                        track.id.0
                    );
                }
                offset += page.items.len() as u32;
                if page.items.len() < 200 || offset >= page.total {
                    break;
                }
            }
            assert_eq!(seen.len(), count, "every id once for {by:?} desc={descending}");
        }
    }
}

pub async fn pages_meet_the_budget() {
    let count = budget::generated_count();
    let (db, repo) = harness::open().await;
    let source = harness::add_source(&db, "Generated", "local").await;
    let tracks = generated(count);
    let start = Instant::now();
    let stats = repo.upsert(source, tracks).await.unwrap();
    let import_time = start.elapsed();
    eprintln!("library generated={count} seed=7 import={import_time:?}");
    assert_eq!(stats.new_tracks as usize, count);
    assert_eq!(stats.new_versions as usize, count);
    vary_state(&db).await;
    assert!(
        cfg!(debug_assertions) || import_time < Duration::from_secs(20),
        "importing {} tracks took {:?}",
        count,
        import_time
    );
    let mut first = Vec::new();
    let mut middle = Vec::new();
    for by in SORTS {
        for descending in [false, true] {
            let sort = TrackSort { by, descending };
            for (offset, limit_ms, times) in [(0, 10, &mut first), (count as u32 / 2, 20, &mut middle)] {
                let start = Instant::now();
                let page = repo.tracks(TrackFilter::All, sort, offset, 200).await.unwrap();
                let elapsed = start.elapsed();
                times.push((elapsed, sort));
                assert_eq!(page.total as usize, count);
                assert_eq!(page.items.len(), 200);
                assert!(
                    cfg!(debug_assertions) || elapsed < Duration::from_millis(limit_ms),
                    "page at {offset} for {sort:?} took {elapsed:?}"
                );
            }
        }
    }
    budget::report("first page", &mut first);
    budget::report("middle page", &mut middle);
    scroll(&db, &repo, count).await;
}

async fn scroll(db: &Db, repo: &LibraryRepo, count: usize) {
    const PAGE: usize = 200;
    let pages = count / PAGE;
    for (sort, sql) in [
        (TrackSort::default(), "SELECT id FROM tracks ORDER BY sort_title, id"),
        (
            TrackSort {
                by: TrackSortKey::Rating,
                descending: true,
            },
            "SELECT track_id FROM track_state ORDER BY rating DESC, track_id DESC",
        ),
    ] {
        // A single ID column is enough to verify every boundary, including tied and absent ratings.
        let expected = db
            .read(move |conn| {
                let mut stmt = conn.prepare(sql)?;
                stmt.query_map([], |row| row.get::<_, i64>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap();
        assert_eq!(expected.len(), count);
        let mut times = Vec::new();
        // Cross the rated/unrated boundary, jump to the middle and end, then revisit
        // pages that fell out of the UI's five-page cache on each forward pass.
        for first in [0, pages / 4 - 5, pages / 2 - 5, pages - 10] {
            for index in (first..first + 10).chain((first..first + 5).rev()) {
                let offset = index * PAGE;
                let start = Instant::now();
                let page = repo
                    .tracks(TrackFilter::All, sort, offset as u32, PAGE as u32)
                    .await
                    .unwrap();
                times.push((start.elapsed(), offset));
                assert_eq!(page.offset as usize, offset);
                assert_eq!(page.total as usize, count);
                let ids: Vec<_> = page.items.iter().map(|track| track.id.0).collect();
                assert_eq!(ids, expected[offset..offset + PAGE], "{sort:?} offset={offset}");
            }
        }
        // Apply the existing middle-page budget to sustained scrolling, including deep offsets.
        let p95 = budget::report(&format!("scroll {sort:?}"), &mut times);
        assert!(
            cfg!(debug_assertions) || p95 < Duration::from_millis(20),
            "{sort:?} scroll p95={p95:?}"
        );
    }
}

async fn explain(db: &Db, sql: String, params: Vec<Value>) -> Vec<String> {
    let sql = format!("EXPLAIN QUERY PLAN {sql}");
    db.read(move |conn| {
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| row.get::<_, String>(3))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
    .await
    .unwrap()
}

fn assert_plan(plan: &[String], index: &str, what: &str) {
    assert!(
        !plan.iter().any(|line| line.contains("TEMP B-TREE")),
        "{what} sorts in memory: {plan:?}"
    );
    let uses_index = plan.iter().any(|line| {
        line.match_indices(index).any(|(position, _)| {
            let rest = &line[position + index.len()..];
            rest.is_empty() || rest.starts_with(' ') || rest.starts_with('(')
        })
    });
    assert!(uses_index, "{what} does not use {index}: {plan:?}");
}

pub async fn main_lists_read_from_indexes() {
    let (db, _) = harness::open().await;
    let track_columns = [
        ("sort_title", "tracks_sort"),
        ("artist_sort", "tracks_sort_artist"),
        ("album_sort", "tracks_sort_album"),
        ("added_at", "tracks_sort_added"),
        ("last_played_at", "tracks_sort_played"),
        ("play_count", "tracks_sort_plays"),
        ("duration_ms", "tracks_sort_duration"),
        ("rating", "tracks_sort_rating"),
    ];
    for (column, index) in track_columns {
        for direction in ["ASC", "DESC"] {
            let sql = format!(
                "SELECT t.id FROM tracks t WHERE t.hidden = 0 \
                 ORDER BY t.{column} {direction}, t.id {direction} LIMIT 200 OFFSET 25000"
            );
            let plan = explain(&db, sql, vec![]).await;
            assert_plan(&plan, index, &format!("tracks by {column} {direction}"));
        }
    }
    let album_columns = [
        ("sort_title", "albums_sort_title"),
        ("artist_sort", "albums_sort_artist"),
        ("year", "albums_sort_year"),
        ("added_at", "albums_sort_added"),
    ];
    for (column, index) in album_columns {
        for direction in ["ASC", "DESC"] {
            let sql = format!(
                "SELECT a.id FROM albums a \
                 WHERE EXISTS(SELECT 1 FROM track_versions v \
                   JOIN sources s ON s.id = v.source_id AND s.enabled \
                   JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE v.album_id = a.id) \
                 ORDER BY a.{column} {direction}, a.id {direction} LIMIT 50"
            );
            let plan = explain(&db, sql, vec![]).await;
            assert_plan(&plan, index, &format!("albums by {column} {direction}"));
        }
    }
    let artists_sql = "SELECT a.id FROM artists a WHERE \
        (EXISTS(SELECT 1 FROM track_artists ta JOIN tracks t ON t.id = ta.track_id AND t.hidden = 0 \
          WHERE ta.artist_id = a.id) \
         OR EXISTS(SELECT 1 FROM albums al JOIN track_versions v ON v.album_id = al.id \
          JOIN sources s ON s.id = v.source_id AND s.enabled \
          JOIN tracks t ON t.id = v.track_id AND t.hidden = 0 WHERE al.artist_id = a.id)) \
        ORDER BY a.sort_name ASC, a.id ASC LIMIT 50";
    let plan = explain(&db, artists_sql.to_owned(), vec![]).await;
    assert_plan(&plan, "artists_sort", "artists");
    let folder_sql = "SELECT track_versions.track_id, ltrim(replace(path, '\\', '/'), '/') \
        FROM track_versions JOIN tracks t ON t.id = track_versions.track_id \
        JOIN sources s ON s.id = track_versions.source_id \
        WHERE track_versions.source_id = ?1 AND path IS NOT NULL \
          AND track_versions.missing_since IS NULL AND s.enabled = 1 AND t.hidden = 0 \
          AND ltrim(replace(path, '\\', '/'), '/') >= ?2 \
          AND ltrim(replace(path, '\\', '/'), '/') < ?3 \
        ORDER BY ltrim(replace(path, '\\', '/'), '/'), track_versions.id"
        .to_owned();
    let plan = explain(
        &db,
        folder_sql,
        vec![
            Value::Integer(1),
            Value::Text("Music/".to_owned()),
            Value::Text("Music0".to_owned()),
        ],
    )
    .await;
    assert_plan(&plan, "track_versions_folder", "folder");
}

/// Every list and filter, on a database that has just been filled. SQLite has no statistics there, so one wrong guess
/// about the order of a join costs seconds.
pub async fn every_list_is_quick_at_once() {
    let count = if cfg!(debug_assertions) { 5_000 } else { 50_000 };
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 300 } else { 40 });
    let (db, repo) = harness::open().await;
    let (big, small) = (
        harness::add_source(&db, "Big", "local").await,
        harness::add_source(&db, "Small", "local").await,
    );
    let mut tracks = generated(count);
    let of_small = tracks.split_off(count - count / 10);
    let genre = tracks[0].remote.genres[0].clone();
    repo.upsert(big, tracks).await.unwrap();
    repo.upsert(small, of_small).await.unwrap();
    let artists = repo.artists(0, 200).await.unwrap().items;
    let artist = artists.iter().max_by_key(|artist| artist.track_count).unwrap().id;
    let album = repo
        .albums(AlbumFilter::All, AlbumSort::default(), 0, 1)
        .await
        .unwrap()
        .items[0]
        .id;

    let mut slow = Vec::new();
    let mut check = |what: String, start: Instant| {
        let elapsed = start.elapsed();
        eprintln!("{what}: {elapsed:?}");
        if elapsed > limit {
            slow.push(format!("{what} took {elapsed:?}"));
        }
    };
    let start = Instant::now();
    let counts = repo.counts().await.unwrap();
    check("counts".into(), start);
    assert_eq!(counts.tracks as usize, count);
    let start = Instant::now();
    assert_eq!(repo.artists(0, 200).await.unwrap().total, counts.artists);
    check("artists".into(), start);
    let start = Instant::now();
    assert_eq!(repo.artist(artist).await.unwrap().artist.id, artist);
    check("one artist".into(), start);
    let start = Instant::now();
    assert_eq!(repo.album(album).await.unwrap().album.id, album);
    check("one album".into(), start);
    for filter in [
        AlbumFilter::All,
        AlbumFilter::Artist(artist),
        AlbumFilter::Genre(genre.clone()),
        AlbumFilter::Compilations,
        AlbumFilter::Source(big),
        AlbumFilter::Source(small),
    ] {
        let start = Instant::now();
        let page = repo.albums(filter.clone(), AlbumSort::default(), 0, 200).await.unwrap();
        check(format!("albums, {filter:?}"), start);
        assert!(!page.items.is_empty(), "{filter:?} has albums");
    }
    for filter in [
        TrackFilter::All,
        TrackFilter::Album(album),
        TrackFilter::Artist(artist),
        TrackFilter::Genre(genre),
        TrackFilter::Source(big),
        TrackFilter::Source(small),
    ] {
        let start = Instant::now();
        let page = repo.tracks(filter.clone(), TrackSort::default(), 0, 200).await.unwrap();
        check(format!("songs, {filter:?}"), start);
        assert!(!page.items.is_empty(), "{filter:?} has songs");
    }
    assert!(slow.is_empty(), "{slow:#?}");
}
