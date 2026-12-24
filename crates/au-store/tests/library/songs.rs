//! The cases of `plan/tools/songs.py` that are about songs, plus the random lives and real songs.

use std::collections::BTreeMap;

use super::{harness, random};

pub async fn run() {
    let (db, repo) = harness::open().await;
    let a = harness::add_source(&db, "A", "local").await;
    let b = harness::add_source(&db, "B", "local").await;
    super::songs_a::run(&db, &repo, a, b).await;
    super::songs_b::run(&db, &repo, a, b).await;

    let lives: u64 = if cfg!(debug_assertions) { 300 } else { 1_000 };
    let mut left_behind = Vec::new();
    let mut swallowed = Vec::new();
    for seed in 0..lives {
        if let Some(kind) = random::life(seed).await {
            if kind == "left behind" {
                left_behind.push(seed);
            } else if kind == "swallowed" {
                swallowed.push(seed);
            }
        }
    }
    assert!(
        left_behind.is_empty(),
        "{lives} random lives (seeds 0..{lives}): nothing the user did is left behind on a song without files; failed at seeds {left_behind:?}"
    );
    assert!(
        swallowed.is_empty(),
        "{lives} random lives (seeds 0..{lives}): no song swallows its neighbour on an album; failed at seeds {swallowed:?}"
    );

    let worlds: u64 = if cfg!(debug_assertions) { 150 } else { 600 };
    let start = 600u64;
    let mut failures: BTreeMap<&'static str, Vec<u64>> = BTreeMap::new();
    for seed in start..start + worlds {
        for wrong in random::real(seed).await {
            failures.entry(wrong).or_default().push(seed);
        }
    }
    for what in [
        "two songs became one",
        "a song fell apart",
        "a like is gone",
        "a like went to another song",
    ] {
        let failed = failures.remove(&what).unwrap_or_default();
        assert!(
            failed.is_empty(),
            "{worlds} times real songs get new titles, albums and ids, one file after the other \
             (seeds {start}..{}): never '{what}'; failed at seeds {failed:?}",
            start + worlds
        );
    }
}
