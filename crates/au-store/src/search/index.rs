//! The in-memory list that answers typo, accent and word-order matches.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeSet, BinaryHeap};

use au_contracts::ids::TrackId;
use nucleo_matcher::{Config, Matcher};
use rusqlite::{Connection, params, params_from_iter};

use super::query::{Query, append_normalized, mask_of, normalize_text, score_haystack};
use super::read::placeholders;
use super::{Shared, read_index};

const ENTRY_SELECT: &str = "SELECT t.id, t.title, t.reading, COALESCE(al.title, ''), \
    COALESCE((SELECT group_concat(ar.name, ' ') FROM track_artists ta JOIN artists ar ON ar.id = ta.artist_id WHERE ta.track_id = t.id), ''), \
    COALESCE((SELECT group_concat(g.name, ' ') FROM track_genres tg JOIN genres g ON g.id = tg.genre_id WHERE tg.track_id = t.id), ''), \
    COALESCE(ts.play_count, 0), COALESCE(ts.liked, 0) \
    FROM tracks t LEFT JOIN albums al ON al.id = t.album_id LEFT JOIN track_state ts ON ts.track_id = t.id";

#[derive(Default)]
pub(super) struct Index {
    pub(super) entries: Vec<Entry>,
    pub(super) ready: bool,
    pub(super) rebuilding: bool,
    pub(super) dirty: BTreeSet<TrackId>,
}

pub(super) struct Entry {
    pub(super) id: TrackId,
    pub(super) title: String,
    pub(super) haystack: String,
    pub(super) mask: u64,
    pub(super) play_count: u32,
    pub(super) liked: bool,
}

struct RawEntry {
    id: i64,
    title: String,
    reading: String,
    album: String,
    artists: String,
    genres: String,
    play_count: i64,
    liked: i64,
}

impl RawEntry {
    fn into_entry(self) -> Entry {
        let title = normalize_text(&self.title);
        let mut haystack = String::with_capacity(
            title.len() + self.artists.len() + self.album.len() + self.genres.len() + self.reading.len() + 4,
        );
        haystack.push_str(&title);
        append_normalized(&mut haystack, &self.artists);
        append_normalized(&mut haystack, &self.album);
        append_normalized(&mut haystack, &self.genres);
        append_normalized(&mut haystack, &self.reading);
        let mask = mask_of(&haystack);
        Entry {
            id: TrackId(self.id),
            title,
            haystack,
            mask,
            play_count: u32::try_from(self.play_count.max(0)).unwrap_or(0),
            liked: self.liked != 0,
        }
    }
}

fn read_raw(row: &rusqlite::Row<'_>) -> rusqlite::Result<RawEntry> {
    Ok(RawEntry {
        id: row.get(0)?,
        title: row.get(1)?,
        reading: row.get(2)?,
        album: row.get(3)?,
        artists: row.get(4)?,
        genres: row.get(5)?,
        play_count: row.get(6)?,
        liked: row.get(7)?,
    })
}

pub(super) fn load_entries_after(conn: &Connection, after: i64, limit: usize) -> rusqlite::Result<Vec<Entry>> {
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let sql = format!("{ENTRY_SELECT} WHERE t.hidden = 0 AND t.id > ?1 ORDER BY t.id LIMIT ?2");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![after, limit], read_raw)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?.into_entry());
    }
    Ok(entries)
}

pub(super) fn load_entries_by_ids(conn: &Connection, ids: &[i64]) -> rusqlite::Result<Vec<Entry>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = format!("{ENTRY_SELECT} WHERE t.hidden = 0 AND t.id IN ({})", placeholders(ids.len()));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(ids.iter().copied()), read_raw)?;
    let mut entries = Vec::new();
    for row in rows {
        entries.push(row?.into_entry());
    }
    Ok(entries)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Candidate {
    pub(super) id: TrackId,
    pub(super) score: u32,
    pub(super) play_count: u32,
    pub(super) liked: bool,
}

impl Ord for Candidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .cmp(&other.score)
            .then_with(|| self.play_count.cmp(&other.play_count))
            .then_with(|| self.liked.cmp(&other.liked))
            .then_with(|| other.id.cmp(&self.id))
    }
}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

pub(super) struct TopK {
    cap: usize,
    heap: BinaryHeap<Reverse<Candidate>>,
}

impl TopK {
    pub(super) fn new(cap: usize) -> Self {
        Self {
            cap,
            heap: BinaryHeap::new(),
        }
    }

    pub(super) fn push(&mut self, candidate: Candidate) {
        if self.cap == 0 {
            return;
        }
        if self.heap.len() < self.cap {
            self.heap.push(Reverse(candidate));
            return;
        }
        if let Some(Reverse(worst)) = self.heap.peek().copied()
            && candidate > worst
        {
            self.heap.pop();
            self.heap.push(Reverse(candidate));
        }
    }

    pub(super) fn into_vec(self) -> Vec<Candidate> {
        self.heap
            .into_iter()
            .map(|Reverse(candidate)| candidate)
            .collect()
    }
}

pub(super) struct MemoryStage {
    pub(super) ready: bool,
    pub(super) scored: Vec<Candidate>,
    pub(super) fallback: Vec<TrackId>,
}

pub(super) fn scan_index(state: &Shared, query: &Query, fts_ids: &[TrackId], cap: usize) -> MemoryStage {
    let index = read_index(state);
    if !index.ready {
        return MemoryStage {
            ready: false,
            scored: Vec::new(),
            fallback: Vec::new(),
        };
    }
    let mut matcher = Matcher::new(Config::DEFAULT);
    let mut top = TopK::new(cap);
    for entry in &index.entries {
        if let Some(score) = score_haystack(query, &entry.title, &entry.haystack, entry.mask, &mut matcher) {
            top.push(Candidate {
                id: entry.id,
                score,
                play_count: entry.play_count,
                liked: entry.liked,
            });
        }
    }
    let mut scored = top.into_vec();
    let mut fallback = Vec::new();
    for &id in fts_ids {
        match index.entries.binary_search_by_key(&id.0, |entry| entry.id.0) {
            Ok(position) => {
                let entry = &index.entries[position];
                if let Some(score) = score_haystack(query, &entry.title, &entry.haystack, entry.mask, &mut matcher)
                {
                    scored.push(Candidate {
                        id,
                        score,
                        play_count: entry.play_count,
                        liked: entry.liked,
                    });
                } else {
                    fallback.push(id);
                }
            }
            Err(_) => fallback.push(id),
        }
    }
    MemoryStage {
        ready: true,
        scored,
        fallback,
    }
}

pub(super) fn merge_candidates(mut candidates: Vec<Candidate>) -> Vec<Candidate> {
    candidates.sort_by_key(|candidate| candidate.id.0);
    let mut merged: Vec<Candidate> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        match merged.last_mut() {
            Some(last) if last.id == candidate.id => {
                if candidate > *last {
                    *last = candidate;
                }
            }
            _ => merged.push(candidate),
        }
    }
    merged.sort_by_key(|candidate| Reverse(*candidate));
    merged
}

pub(super) fn patch_entries(entries: &mut Vec<Entry>, mut updates: Vec<(TrackId, Option<Entry>)>) {
    if updates.is_empty() {
        return;
    }
    updates.sort_by_key(|(id, _)| id.0);
    if updates.len() <= 16 {
        for (id, entry) in updates {
            match entries.binary_search_by_key(&id.0, |existing| existing.id.0) {
                Ok(position) => match entry {
                    Some(entry) => entries[position] = entry,
                    None => {
                        entries.remove(position);
                    }
                },
                Err(position) => {
                    if let Some(entry) = entry {
                        entries.insert(position, entry);
                    }
                }
            }
        }
        return;
    }
    let mut merged = Vec::with_capacity(entries.len() + updates.len());
    let mut old = std::mem::take(entries).into_iter().peekable();
    for (id, replacement) in updates {
        while let Some(entry) = old.next_if(|entry| entry.id.0 < id.0) {
            merged.push(entry);
        }
        let _ = old.next_if(|entry| entry.id.0 == id.0);
        if let Some(entry) = replacement {
            merged.push(entry);
        }
    }
    merged.extend(old);
    *entries = merged;
}
