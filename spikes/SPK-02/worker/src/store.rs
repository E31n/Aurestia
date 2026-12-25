//! Songs in SQLite on OPFS, with the search table of `plan/contracts/05-store.md`.

use std::cell::RefCell;

use rusqlite::{Connection, OptionalExtension, params};
use spk02_shared::ToPage;
use sqlite_wasm_rs::WasmOsCallback;
use sqlite_wasm_vfs::sahpool::{OpfsSAHPoolCfg, install};

use crate::{breathe, now, tell};

type Result<T> = std::result::Result<T, String>;

const SCHEMA: &str = r#"
PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-16000;
CREATE TABLE IF NOT EXISTS tracks (id INTEGER PRIMARY KEY, title TEXT NOT NULL, artist TEXT NOT NULL, album TEXT NOT NULL, duration_ms INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS by_title ON tracks(title COLLATE NOCASE);
CREATE VIRTUAL TABLE IF NOT EXISTS tracks_fts USING fts5(title, artists, album, genres, reading, content='', contentless_delete=1, tokenize="unicode61 remove_diacritics 2", prefix='2 3');
"#;
const ADJECTIVES: [&str; 20] = [
    "Glass", "Cold", "Hidden", "Painted", "Quiet", "Copper", "Electric", "Silver", "Lunar", "Distant", "Autumn",
    "Velvet", "Midnight", "Tiny", "Hollow", "Summer", "Faded", "Paper", "Pale", "Lucky",
];
const PLACES: [&str; 20] = [
    "Station", "Crossing", "Library", "Sky", "Signal", "Street", "Harbour", "Radio", "Grove", "Window", "Moon", "Sea",
    "Island", "Beacon", "Lantern", "Viaduct", "Mountain", "Parade", "Garden", "Orchard",
];

thread_local! {
    static DB: RefCell<Option<Connection>> = const { RefCell::new(None) };
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

fn with<T>(run: impl FnOnce(&mut Connection) -> rusqlite::Result<T>) -> Result<T> {
    DB.with_borrow_mut(|db| run(db.as_mut().ok_or("the database is not open")?).map_err(text))
}

pub async fn open() -> Result<u32> {
    install::<WasmOsCallback>(&OpfsSAHPoolCfg::default(), true)
        .await
        .map_err(text)?;
    let db = Connection::open("spk02.db").map_err(text)?;
    let mode: String = db
        .query_row("PRAGMA journal_mode=TRUNCATE", [], |row| row.get(0))
        .map_err(text)?;
    if mode != "truncate" {
        return Err(format!("the journal is {mode}"));
    }
    db.execute_batch(SCHEMA).map_err(text)?;
    DB.set(Some(db));
    count()
}

fn count() -> Result<u32> {
    with(|db| db.query_row("SELECT count(*) FROM tracks", [], |row| row.get(0)))
}

fn song(id: u32) -> (String, String, String) {
    let pick = |step: u32, words: &'static [&'static str; 20]| words[(id.wrapping_mul(step) >> 7) as usize % 20];
    (
        format!(
            "{} {} {id}",
            pick(2_654_435_761, &ADJECTIVES),
            pick(1_597_334_677, &PLACES)
        ),
        format!(
            "The {} {}",
            pick(3_812_015_801, &ADJECTIVES),
            pick(958_689_279, &PLACES)
        ),
        format!("{} {}", pick(1_103_515_245, &PLACES), id / 11),
    )
}

pub async fn import(songs: u32, batch: u32) -> Result<()> {
    let (began, mut longest, mut done) = (now(), 0.0_f64, 0);
    let first = with(|db| {
        db.query_row("SELECT coalesce(max(id), 0) FROM tracks", [], |row| {
            row.get::<_, u32>(0)
        })
    })?;
    while done < songs {
        let slice = now();
        let end = (done + batch).min(songs);
        with(|db| {
            let all = db.transaction()?;
            {
                let mut track = all.prepare_cached("INSERT INTO tracks VALUES (?1, ?2, ?3, ?4, ?5)")?;
                let mut found = all.prepare_cached("INSERT INTO tracks_fts(rowid, title, artists, album, genres, reading) VALUES (?1, ?2, ?3, ?4, 'Ambient', '')")?;
                for id in first + done + 1..=first + end {
                    let (title, artist, album) = song(id);
                    track.execute(params![id, title, artist, album, 180_000 + id % 90_000])?;
                    found.execute(params![id, title, artist, album])?;
                }
            }
            all.commit()
        })?;
        done = end;
        longest = longest.max(now() - slice);
        breathe().await;
    }
    tell(&ToPage::Done {
        what: format!("import {songs} by {batch}"),
        ms: now() - began,
        longest_ms: longest,
        songs: count()?,
    });
    Ok(())
}

/// The whole index again, as after an update that changes how words are cut.
pub async fn rebuild(batch: u32) -> Result<()> {
    let (began, mut longest) = (now(), 0.0_f64);
    with(|db| db.execute_batch("INSERT INTO tracks_fts(tracks_fts) VALUES ('delete-all')"))?;
    longest = longest.max(now() - began);
    let mut last = 0_u32;
    loop {
        let slice = now();
        let limit = if batch == 0 { u32::MAX } else { batch };
        let next = with(|db| {
            let all = db.transaction()?;
            let end: Option<u32> = all
                .query_row(
                    "SELECT max(id) FROM (SELECT id FROM tracks WHERE id > ?1 ORDER BY id LIMIT ?2)",
                    params![last, limit],
                    |row| row.get(0),
                )
                .optional()?
                .flatten();
            if let Some(end) = end {
                all.execute(
                    "INSERT INTO tracks_fts(rowid, title, artists, album, genres, reading) SELECT id, title, artist, album, 'Ambient', '' FROM tracks WHERE id > ?1 AND id <= ?2",
                    params![last, end],
                )?;
            }
            all.commit()?;
            Ok(end)
        })?;
        longest = longest.max(now() - slice);
        match next {
            Some(end) => last = end,
            None => break,
        }
        breathe().await;
    }
    tell(&ToPage::Done {
        what: format!("rebuild by {batch}"),
        ms: now() - began,
        longest_ms: longest,
        songs: count()?,
    });
    Ok(())
}

/// How a search orders what it finds.
#[derive(Clone, Copy, Debug)]
pub enum Order {
    /// `bm25`, which first counts every row with one of the words.
    Rank,
    /// The first of them as they come, sorted here.
    Own,
}

pub fn search(words: &str, order: Order) -> Result<(Vec<String>, f64)> {
    let began = now();
    let query: Vec<String> = words
        .split_whitespace()
        .map(|word| format!("\"{}\"*", word.replace('"', "\"\"")))
        .collect();
    if query.is_empty() {
        return Ok((Vec::new(), 0.0));
    }
    let titles = with(|db| {
        let mut find = db.prepare_cached(match order {
            Order::Rank => "SELECT t.title || ' · ' || t.artist FROM tracks_fts f JOIN tracks t ON t.id = f.rowid WHERE tracks_fts MATCH ?1 ORDER BY rank LIMIT 50",
            Order::Own => "SELECT t.title || ' · ' || t.artist FROM tracks_fts f JOIN tracks t ON t.id = f.rowid WHERE tracks_fts MATCH ?1 LIMIT 500",
        })?;
        let rows = find.query_map([query.join(" ")], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<Vec<String>>>()
    })?;
    Ok((
        if matches!(order, Order::Own) {
            best(titles, words)
        } else {
            titles
        },
        now() - began,
    ))
}

/// Titles that begin with the words first, then the short ones.
fn best(mut titles: Vec<String>, words: &str) -> Vec<String> {
    let words = words.to_lowercase();
    titles.sort_by_cached_key(|title| (!title.to_lowercase().starts_with(&words), title.len()));
    titles.truncate(50);
    titles
}

/// Every first letters somebody could type on the way to a title.
pub async fn race(searches: u32, order: Order) -> Result<()> {
    let mut times = Vec::new();
    // By letters: one letter finds half of the songs.
    let mut slowest = [0.0_f64; 9];
    for turn in 0..searches {
        let (title, artist, _) = song(turn * 37 + 1);
        let whole = if turn % 2 == 0 { title } else { artist };
        let letters = 1 + turn as usize % 9;
        let typed: String = whole.chars().take(letters).collect();
        let took = search(&typed, order)?.1;
        slowest[letters - 1] = slowest[letters - 1].max(took);
        times.push(took);
        breathe().await;
    }
    times.sort_by(f64::total_cmp);
    let at = |share: f64| times[((times.len() - 1) as f64 * share).round() as usize];
    tell(&ToPage::Raced {
        what: format!("{order:?}"),
        p50_ms: at(0.5),
        p95_ms: at(0.95),
        worst_ms: at(1.0),
        slowest: slowest.to_vec(),
    });
    Ok(())
}

pub fn clear() -> Result<()> {
    with(|db| db.execute_batch("DELETE FROM tracks; INSERT INTO tracks_fts(tracks_fts) VALUES ('delete-all');"))?;
    tell(&ToPage::Done {
        what: "clear".into(),
        ms: 0.0,
        longest_ms: 0.0,
        songs: count()?,
    });
    Ok(())
}
