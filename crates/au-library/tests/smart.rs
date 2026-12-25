//! Smart rules against the same store the engine uses.
#![cfg(test)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use au_contracts::engine::{Rule, RuleField as F, RuleOp as Op, RuleValue as V, SmartRules, TrackSort, TrackSortKey};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::library::StateField;
use au_contracts::model::{Codec, MusicalKey, PlaylistKind};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_library::matching::key_track;
use au_library::smart::compile;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::media::{MediaRepo, TrackAnalysis};
use au_store::playlists::{NewPlaylist, PlaylistRepo};
use au_store::sources::SourceRepo;
use au_store::state::StateRepo;
use au_testkit::{FakeRuntime, START, library};

const DAY: i64 = 86_400_000;
const TITLE: &str = "Ｃafé '100%_'; --";

struct Kit {
    rt: Arc<FakeRuntime>,
    db: Db,
    ids: Vec<TrackId>,
    source: SourceId,
}

impl Kit {
    fn new(n: usize) -> Self {
        let rt = FakeRuntime::new();
        let db = rt
            .block_on(Db::open(
                DbConfig {
                    location: DbLocation::Memory,
                    readers: 1,
                },
                rt.clone(),
            ))
            .unwrap();
        let source = rt
            .block_on(SourceRepo::new(db.clone()).add(
                SourceConfig {
                    id: SourceId(0),
                    name: "Songs".into(),
                    kind: SourceKind::Local,
                    enabled: true,
                    priority: 0,
                    base_url: None,
                    username: None,
                    options: serde_json::json!({}),
                },
                START,
            ))
            .unwrap();
        let mut songs = library(386, n);
        for (i, t) in songs.iter_mut().enumerate() {
            t.title = format!("Song {i:05}");
            t.artists = vec!["Group".into()];
            t.album = None;
            t.album_artist = None;
            t.genres.clear();
            t.play_count = Some((i % 11) as u32);
            t.last_played_at = (!i.is_multiple_of(3)).then_some(START - (i % 180) as i64 * DAY);
            t.added_at = Some(START - i as i64 * DAY);
            t.year = Some(1980 + (i % 40) as u16);
        }
        let first = &mut songs[0];
        first.title = TITLE.into();
        first.artists.push("Guest".into());
        first.album = Some("Sky".into());
        first.album_artist = Some("Collective".into());
        first.compilation = Some(false);
        first.duration_ms = 160_001;
        first.genres = vec!["Jazz".into()];
        first.format.codec = Codec::Flac;
        let repo = LibraryRepo::new(db.clone());
        let keyed = songs.iter().map(|t| key_track(source, t, None)).collect();
        rt.block_on(repo.upsert(source, keyed)).unwrap();
        let ids = rt
            .block_on(repo.item_tracks(source, songs.into_iter().map(|s| s.item).collect()))
            .unwrap();
        Self { rt, db, ids, source }
    }

    fn matches(&self, rules: &SmartRules) -> Vec<TrackId> {
        self.rt
            .block_on(compile(rules).unwrap().ids(&self.db, START, rules.sort))
            .unwrap()
    }
}

fn rule(field: F, op: Op, value: V) -> Rule {
    Rule {
        field,
        op,
        value,
        negate: false,
    }
}

fn rules(rows: Vec<Rule>) -> SmartRules {
    SmartRules {
        match_all: true,
        rules: rows,
        sort: TrackSort::default(),
        limit: None,
    }
}

fn text(s: &str) -> V {
    V::Text(s.into())
}

#[test]
fn every_field_with_every_allowed_operator() {
    let k = Kit::new(3);
    let id = k.ids[0];
    let lists = PlaylistRepo::new(k.db.clone());
    let list =
        k.rt.block_on(lists.create(NewPlaylist::manual("Manual"), START))
            .unwrap();
    k.rt.block_on(lists.insert_at(list, 0, id, START)).unwrap();
    k.rt.block_on(StateRepo::new(k.db.clone()).set_state(
        vec![id],
        StateField::Rating { stars: Some(4) },
        vec![],
        START,
    ))
    .unwrap();
    k.rt.block_on(MediaRepo::new(k.db.clone()).save_analysis(TrackAnalysis {
        track: id,
        algo_version: 1,
        peaks: None,
        features: None,
        bpm: Some(121.5),
        beat_grid: None,
        key: Some(MusicalKey {
            pitch_class: 0,
            minor: false,
        }),
        loudness_lufs: None,
        silence_head_ms: None,
        silence_tail_ms: None,
        analysed_at: START,
    }))
    .unwrap();
    for (field, value) in [
        (F::Title, text(TITLE)),
        (F::Artist, text("guest")),
        (F::Album, text("sky")),
        (F::AlbumArtist, text("collective")),
        (F::Genre, text("jazz")),
        (F::Key, text("8B")),
        (F::Codec, text("FLAC")),
        (F::Year, V::Number(1980.)),
        (F::DurationMs, V::Number(160_001.)),
        (F::Rating, V::Number(4.)),
        (F::PlayCount, V::Number(0.)),
        (F::SkipCount, V::Number(0.)),
        (F::Bpm, V::Number(121.5)),
        (F::Liked, V::Flag(false)),
        (F::Lossless, V::Flag(true)),
        (F::Added, V::Days(1)),
        (F::LastPlayed, V::Days(1)),
        (F::Source, V::Id(k.source.0)),
        (F::InPlaylist, V::Id(list.0)),
    ] {
        for op in [
            Op::Is,
            Op::StartsWith,
            Op::Contains,
            Op::GreaterThan,
            Op::LessThan,
            Op::Between,
            Op::WithinDays,
        ] {
            let allowed = match (&value, op) {
                (V::Days(_), _) => op == Op::WithinDays,
                (_, Op::Is) => true,
                (V::Number(_), Op::LessThan | Op::GreaterThan | Op::Between) => true,
                (V::Text(_), Op::Contains | Op::StartsWith) => !matches!(field, F::Codec | F::Key),
                _ => false,
            };
            let input = match (&value, op) {
                (V::Number(n), Op::Between) => V::Range { from: *n, to: *n },
                _ => value.clone(),
            };
            let set = rules(vec![rule(field, op, input)]);
            if allowed {
                let found = k.matches(&set);
                if field == F::LastPlayed {
                    assert_eq!(found, [k.ids[1]]);
                } else {
                    assert_eq!(
                        found.contains(&id),
                        !matches!(op, Op::LessThan | Op::GreaterThan),
                        "{set:?}"
                    );
                }
            } else {
                let err = compile(&set).unwrap_err();
                assert_eq!(err.code, ErrorCode::InvalidInput);
                assert!(err.message.contains(&format!("{field:?}")));
            }
        }
    }
    for bad in [
        rule(F::Year, Op::Is, V::Number(2.5)),
        rule(F::Rating, Op::Is, V::Number(6.)),
        rule(F::Bpm, Op::Is, V::Number(f64::NAN)),
        rule(F::Liked, Op::Is, V::Number(1.)),
        rule(F::Genre, Op::Contains, text("  ")),
        rule(F::Added, Op::WithinDays, V::Days(0)),
        rule(F::DurationMs, Op::Between, V::Range { from: 10., to: 1. }),
    ] {
        assert_eq!(compile(&rules(vec![bad])).unwrap_err().code, ErrorCode::InvalidInput);
    }
    for (field, value) in [(F::Bpm, V::Number(120.)), (F::Key, text("8A"))] {
        let mut row = rule(field, Op::Is, value);
        row.negate = true;
        assert_eq!(k.matches(&rules(vec![row])), [id]);
    }
    let mut row = rule(F::Genre, Op::Is, text("Jazz"));
    row.negate = true;
    assert_eq!(k.matches(&rules(vec![row])), k.ids[1..]);
}

#[test]
fn the_editor_requires_one_to_thirty_two_rules_and_a_positive_limit() {
    let row = rule(F::PlayCount, Op::Is, V::Number(0.));
    let mut set = rules(vec![row.clone(); 32]);
    assert!(compile(&set).is_ok());
    set.rules.push(row);
    assert_eq!(compile(&set).unwrap_err().code, ErrorCode::InvalidInput);
    set.rules.truncate(1);
    set.limit = Some(0);
    assert_eq!(compile(&set).unwrap_err().code, ErrorCode::InvalidInput);
    assert_eq!(compile(&rules(Vec::new())).unwrap_err().code, ErrorCode::InvalidInput);
}

#[test]
fn text_is_never_sql() {
    let k = Kit::new(4);
    for needle in ["%", "_", "'", ";", "cafe '100%_'; --"] {
        assert_eq!(
            k.matches(&rules(vec![rule(F::Title, Op::Contains, text(needle))])),
            [k.ids[0]]
        );
    }
    assert!(
        k.matches(&rules(vec![rule(F::Title, Op::Contains, text("' OR 1=1; --"))]))
            .is_empty()
    );
    assert_eq!(
        k.matches(&rules(vec![rule(F::Title, Op::StartsWith, text("café"))])),
        [k.ids[0]]
    );
}

#[test]
fn limit_with_sort() {
    let k = Kit::new(40);
    let mut set = rules(vec![rule(F::Year, Op::GreaterThan, V::Number(1900.))]);
    set.sort = TrackSort {
        by: TrackSortKey::Added,
        descending: true,
    };
    set.limit = Some(5);
    assert_eq!(k.matches(&set), k.ids[..5]);
    let reverse = TrackSort {
        descending: false,
        ..set.sort
    };
    let page =
        k.rt.block_on(compile(&set).unwrap().run(&k.db, START, reverse, 1, 2))
            .unwrap();
    assert_eq!((page.total, page.offset), (5, 1));
    assert_eq!(
        page.items.iter().map(|t| t.id).collect::<Vec<_>>(),
        [k.ids[3], k.ids[2]]
    );
    set.sort.by = TrackSortKey::Random;
    let draw = |now, id| {
        k.rt.block_on(compile(&set).unwrap().playlist(id).ids(&k.db, now, set.sort))
            .unwrap()
    };
    let a = au_contracts::ids::PlaylistId(1);
    assert_eq!(draw(START, a), draw(START + DAY - 1, a));
    assert_ne!(draw(START, a), draw(START + DAY, a));
    assert_ne!(draw(START, a), draw(START, au_contracts::ids::PlaylistId(2)));
}

#[test]
fn in_playlist_cannot_loop() {
    let k = Kit::new(6);
    let lists = PlaylistRepo::new(k.db.clone());
    let inside = |id| rules(vec![rule(F::InPlaylist, Op::Is, V::Id(id))]);
    let mut set = rules(vec![rule(F::Year, Op::GreaterThan, V::Number(1981.))]);
    set.limit = Some(2);
    let a = k.rt.block_on(lists.save_smart(None, "A", &set, START)).unwrap();
    let b = k.rt.block_on(lists.save_smart(None, "B", &inside(a.0), START)).unwrap();
    let err =
        k.rt.block_on(lists.save_smart(Some(a), "Loop", &inside(b.0), START))
            .unwrap_err();
    assert_eq!(err.code, ErrorCode::Conflict);
    assert_eq!(k.matches(&inside(b.0)), k.ids[2..4]);

    // Simulate old data through the generic import path. Cutting the back edge leaves the other rule usable.
    let next = b.0 + 1;
    let mut legacy = inside(next);
    legacy.match_all = false;
    legacy.rules.push(rule(F::Year, Op::Is, V::Number(1981.)));
    let list = NewPlaylist {
        kind: PlaylistKind::Smart,
        rules: Some(legacy),
        ..NewPlaylist::manual("Old")
    };
    let old = k.rt.block_on(lists.create(list, START)).unwrap();
    assert_eq!(old.0, next);
    assert_eq!(k.matches(&inside(old.0)), [k.ids[1]]);
}

#[test]
fn random_rules_agree_with_plain_loop() {
    let k = Kit::new(2_000);
    let tracks =
        k.rt.block_on(LibraryRepo::new(k.db.clone()).tracks_by_ids(k.ids.clone()))
            .unwrap();
    let mut rng = fastrand::Rng::with_seed(478);
    for _ in 0..60 {
        let year = rng.u16(1980..2020);
        let plays = rng.u32(0..11);
        let days = rng.u32(1..180);
        let mut set = rules(vec![
            rule(F::Year, Op::GreaterThan, V::Number(f64::from(year))),
            rule(F::PlayCount, Op::LessThan, V::Number(f64::from(plays))),
            rule(F::LastPlayed, Op::WithinDays, V::Days(days)),
        ]);
        set.match_all = rng.bool();
        for row in &mut set.rules {
            row.negate = rng.bool();
        }
        set.sort = TrackSort {
            by: TrackSortKey::Added,
            descending: true,
        };
        let mut expected = Vec::new();
        for track in &tracks {
            let checks = [
                track.year.is_some_and(|n| n > year),
                track.state.play_count < plays,
                track
                    .state
                    .last_played_at
                    .is_some_and(|at| at >= START - i64::from(days) * DAY),
            ];
            let mut results = checks.into_iter().zip(&set.rules).map(|(ok, row)| ok != row.negate);
            let matched = if set.match_all {
                results.all(|ok| ok)
            } else {
                results.any(|ok| ok)
            };
            if matched {
                expected.push(track.id);
            }
        }
        assert_eq!(k.matches(&set), expected, "{set:?}");
    }
}

#[test]
fn fast() {
    let k = Kit::new(50_000);
    let set = rules(vec![
        rule(F::Title, Op::StartsWith, text("song")),
        rule(F::PlayCount, Op::GreaterThan, V::Number(7.)),
        rule(F::Year, Op::Between, V::Range { from: 1990., to: 2010. }),
        rule(F::DurationMs, Op::GreaterThan, V::Number(120_000.)),
        rule(F::LastPlayed, Op::WithinDays, V::Days(90)),
    ]);
    let start = Instant::now();
    let page =
        k.rt.block_on(compile(&set).unwrap().run(&k.db, START, set.sort, 0, 50))
            .unwrap();
    let elapsed = start.elapsed();
    eprintln!("5 rules over 50,000 songs: {elapsed:?}");
    assert_eq!(page.items.len(), 50);
    if !cfg!(debug_assertions) {
        assert!(elapsed < Duration::from_millis(30), "{elapsed:?}");
    }
}
