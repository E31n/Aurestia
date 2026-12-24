//! The random lives and real songs of `plan/tools/songs.py`, with fastrand.

use std::collections::{BTreeMap, BTreeSet};

use au_contracts::ids::{SourceId, TrackId};
use au_store::db::Db;
use au_store::library::LibraryRepo;
use rusqlite::types::Value;

use super::harness;

pub async fn life(seed: u64) -> Option<&'static str> {
    let (db, repo) = harness::open().await;
    let mut rng = fastrand::Rng::with_seed(seed);
    let source_count = rng.usize(1..5);
    let mut sources = Vec::with_capacity(source_count);
    for index in 0..source_count {
        sources.push(harness::add_source(&db, &index.to_string(), "local").await);
    }
    for step in 0..14i64 {
        let before: BTreeSet<TrackId> = db
            .read(|conn| {
                let mut stmt = conn.prepare("SELECT track_id FROM track_versions WHERE missing_since IS NULL")?;
                let rows = stmt.query_map([], |row| Ok(TrackId(row.get(0)?)))?;
                rows.collect::<rusqlite::Result<Vec<_>>>()
            })
            .await
            .unwrap()
            .into_iter()
            .collect();
        let source = sources[rng.usize(0..sources.len())];
        let item = rng.u32(0..4).to_string();
        let what = rng.u32(0..8);
        if what < 5 || before.is_empty() {
            let key = match rng.u32(0..3) {
                0 | 1 => "x|a",
                _ => "y|a",
            };
            let number = match rng.u32(0..4) {
                0 => None,
                1 | 2 => Some(1),
                _ => Some(2),
            };
            let mbid = match rng.u32(0..3) {
                0 | 1 => None,
                _ => Some("m"),
            };
            harness::upsert(
                &db,
                &repo,
                source,
                crate::song_args!(
                    item.as_str(),
                    "X",
                    key,
                    60_000,
                    Some("Album"),
                    Some(1),
                    number,
                    &[("A", "a")],
                    &[],
                    mbid,
                    "flac",
                    "",
                    step
                ),
            )
            .await;
            let not_playable: BTreeSet<TrackId> = db
                .read(|conn| {
                    let mut stmt = conn.prepare(
                        "SELECT id FROM tracks WHERE id NOT IN \
                         (SELECT track_id FROM track_versions WHERE missing_since IS NULL)",
                    )?;
                    let rows = stmt.query_map([], |row| Ok(TrackId(row.get(0)?)))?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                })
                .await
                .unwrap()
                .into_iter()
                .collect();
            if !before.is_disjoint(&not_playable) {
                return Some("left behind");
            }
        } else if what == 5 {
            let delta = rng.i64(0..3);
            harness::missing(&repo, source, &[item.as_str()], step - delta).await;
        } else {
            let position = rng.usize(0..before.len());
            let track = *before.iter().nth(position).unwrap();
            if what == 6 {
                harness::like(&db, track).await;
            } else {
                let text = format!("text {step}");
                harness::user_lyrics(&db, track, "", &text).await;
            }
        }
        let swallowed = db
            .read(|conn| {
                conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM track_versions a JOIN track_versions b \
                     ON b.track_id = a.track_id AND b.source_id = a.source_id AND b.album_id = a.album_id \
                     AND b.track_no <> a.track_no \
                     WHERE a.missing_since IS NULL AND b.missing_since IS NULL)",
                    [],
                    |row| row.get::<_, bool>(0),
                )
            })
            .await
            .unwrap();
        if swallowed {
            return Some("swallowed");
        }
    }
    None
}

#[derive(Clone)]
struct FileEntry {
    song: usize,
    key: String,
    mbid: Option<String>,
    album: String,
    track_no: u16,
    duration_ms: u32,
    codec: &'static str,
}

type Files = BTreeMap<(SourceId, String), FileEntry>;

async fn scan(names: &[(SourceId, String)], at: i64, files: &Files, repo: &LibraryRepo) {
    for (source, item) in names {
        let Some(entry) = files.get(&(*source, item.clone())) else {
            continue;
        };
        let spec = harness::keyed(&crate::song_args!(
            item.as_str(),
            "X",
            entry.key.as_str(),
            entry.duration_ms,
            Some(entry.album.as_str()),
            Some(1),
            Some(entry.track_no),
            &[("A", "a")],
            &[],
            entry.mbid.as_deref(),
            entry.codec,
            "",
            at
        ));
        repo.upsert(*source, vec![spec]).await.unwrap();
    }
}

async fn holds(db: &Db, files: &Files) -> BTreeSet<(usize, TrackId)> {
    let rows: Vec<(i64, String, i64)> = db
        .read(|conn| {
            let mut stmt = conn.prepare(
                "SELECT source_id, item, track_id FROM track_versions WHERE missing_since IS NULL",
            )?;
            let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap();
    let mut out = BTreeSet::new();
    for (source, item, track) in rows {
        if let Some(entry) = files.get(&(SourceId(source), item)) {
            out.insert((entry.song, TrackId(track)));
        }
    }
    out
}

pub async fn real(seed: u64) -> Vec<&'static str> {
    let (db, repo) = harness::open().await;
    let mut rng = fastrand::Rng::with_seed(seed);
    let source_count = match rng.u32(0..4) {
        0 => 1,
        1 | 2 => 2,
        _ => 3,
    };
    let mut sources = Vec::with_capacity(source_count);
    for index in 0..source_count {
        sources.push(harness::add_source(&db, &index.to_string(), "local").await);
    }
    let same = rng.f64() < 0.5;
    let song_count = match rng.u32(0..3) {
        0 | 1 => 2,
        _ => 3,
    };
    let id_chance = match rng.u32(0..3) {
        0 => 0.0,
        1 => 0.5,
        _ => 1.0,
    };
    let songs: Vec<usize> = (0..song_count).collect();
    let mut files: Files = BTreeMap::new();
    for source in &sources {
        for song in &songs {
            for copy in ["a", "b", "c"] {
                let include = if copy == "a" && *source == sources[0] {
                    true
                } else {
                    let chance = if copy == "a" { 0.75 } else { 0.2 };
                    rng.f64() < chance && !(same && copy == "c")
                };
                if !include {
                    continue;
                }
                let (album, track_no) = if copy == "c" {
                    ("Best".to_owned(), 20 + *song as u16)
                } else {
                    ("Album".to_owned(), [1u16, 2, 11][*song])
                };
                let mbid = if rng.f64() < id_chance {
                    Some(format!("id{song}"))
                } else {
                    None
                };
                let duration_ms = 60_000 + [0u32, 300, 900][rng.u32(0..3) as usize];
                let codec = if rng.u32(0..2) == 0 { "flac" } else { "mp3" };
                files.insert(
                    (*source, format!("{song}{copy}")),
                    FileEntry {
                        song: *song,
                        key: if same {
                            "same|a".to_owned()
                        } else {
                            format!("{song}|a")
                        },
                        mbid,
                        album,
                        track_no,
                        duration_ms,
                        codec,
                    },
                );
            }
        }
    }
    let mut order: Vec<(SourceId, String)> = files.keys().cloned().collect();
    rng.shuffle(&mut order);
    scan(&order, 0, &files, &repo).await;
    let initial = holds(&db, &files).await;
    let unique_songs: BTreeSet<usize> = initial.iter().map(|(song, _)| *song).collect();
    let unique_tracks: BTreeSet<TrackId> = initial.iter().map(|(_, track)| *track).collect();
    if unique_songs.len() < initial.len() || unique_tracks.len() < initial.len() {
        return Vec::new();
    }
    let mut liked: BTreeSet<usize> = BTreeSet::new();
    for song in &songs {
        if rng.f64() < 0.5 {
            liked.insert(*song);
        }
    }
    for (song, track) in &initial {
        if liked.contains(song) {
            harness::exec(
                &db,
                "INSERT INTO track_state(track_id, liked) VALUES (?1, 1)",
                vec![Value::Integer(track.0)],
            )
            .await;
        }
    }
    for turn in 1..=2i64 {
        let what = match rng.u32(0..5) {
            0 => "title",
            1 => "album",
            2 => "ids",
            3 => "title album",
            _ => "names",
        };
        let which: BTreeSet<usize> = if same || rng.f64() < 0.3 {
            songs.iter().copied().collect()
        } else {
            let pick = songs[rng.usize(0..songs.len())];
            BTreeSet::from([pick])
        };
        let mut order: Vec<(SourceId, String)> = files.keys().cloned().collect();
        rng.shuffle(&mut order);
        let turns: Vec<Option<SourceId>> = if rng.f64() < 0.4 {
            vec![None]
        } else {
            let mut shuffled = sources.clone();
            rng.shuffle(&mut shuffled);
            shuffled.into_iter().map(Some).collect()
        };
        let only_first = (what == "ids" || (what == "album" && (turn == 2 || !same))) && rng.f64() < 0.5;
        let iter_turns: Vec<Option<SourceId>> = if only_first {
            turns.iter().take(1).copied().collect()
        } else {
            turns.clone()
        };
        for source in iter_turns {
            let changed: Vec<(SourceId, String)> = order
                .iter()
                .filter(|(file_source, _)| source.is_none() || Some(*file_source) == source)
                .cloned()
                .collect();
            if what == "names" {
                let mut new_names = Vec::with_capacity(changed.len());
                for (file_source, item) in &changed {
                    let new_item = format!("{item}'");
                    if let Some(entry) = files.remove(&(*file_source, item.clone())) {
                        files.insert((*file_source, new_item.clone()), entry);
                    }
                    new_names.push((*file_source, new_item));
                }
                scan(&new_names, turn, &files, &repo).await;
                let changed_sources: BTreeSet<SourceId> =
                    changed.iter().map(|(file_source, _)| *file_source).collect();
                for changed_source in changed_sources {
                    let old_items: Vec<String> = changed
                        .iter()
                        .filter(|(file_source, _)| *file_source == changed_source)
                        .map(|(_, item)| item.clone())
                        .collect();
                    repo.missing(changed_source, old_items, turn).await.unwrap();
                }
                continue;
            }
            for key in &changed {
                if let Some(file) = files.get_mut(key) {
                    if what.contains("title") && which.contains(&file.song) {
                        file.key = if same {
                            format!("new{turn}|a")
                        } else {
                            format!("new{turn} {}|a", file.song)
                        };
                    }
                    if what.contains("album") {
                        file.album.push('!');
                    }
                    if what == "ids" {
                        file.mbid = Some(format!("id{}", file.song));
                    }
                }
                scan(std::slice::from_ref(key), 0, &files, &repo).await;
            }
        }
    }
    let all: Vec<(SourceId, String)> = files.keys().cloned().collect();
    scan(&all, 0, &files, &repo).await;
    scan(&all, 0, &files, &repo).await;
    let found = holds(&db, &files).await;
    let likes: BTreeSet<TrackId> = db
        .read(|conn| {
            let mut stmt = conn.prepare("SELECT track_id FROM track_state WHERE liked")?;
            let rows = stmt.query_map([], |row| Ok(TrackId(row.get(0)?)))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
        })
        .await
        .unwrap()
        .into_iter()
        .collect();
    let mut wrong = Vec::new();
    let unique_tracks: BTreeSet<TrackId> = found.iter().map(|(_, track)| *track).collect();
    let unique_songs: BTreeSet<usize> = found.iter().map(|(song, _)| *song).collect();
    if unique_tracks.len() < found.len() {
        wrong.push("two songs became one");
    }
    if unique_songs.len() < found.len() {
        wrong.push("a song fell apart");
    }
    if found
        .iter()
        .any(|(song, track)| liked.contains(song) && !likes.contains(track))
    {
        wrong.push("a like is gone");
    }
    if found
        .iter()
        .any(|(song, track)| !liked.contains(song) && likes.contains(track))
    {
        wrong.push("a like went to another song");
    }
    wrong
}
