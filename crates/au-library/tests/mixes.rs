//! Daily selections and radio use local dates and bounded listening history.
#![cfg(test)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use au_contracts::engine::MixKind;
use au_contracts::error::CoreError;
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::library::StateField;
use au_contracts::provider::{
    Capabilities, Health, MediaProvider, ScanSink, SimilarItem, SourceConfig, SourceKind, StreamRequest, StreamSource,
    SyncCursor,
};
use au_contracts::rt::{BoxFut, Runtime};
use au_library::matching::key_track;
use au_library::mixes::{self, Context, Session};
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_store::state::{PlayRecord, StateRepo};
use au_testkit::{FakePlatform, FakeProvider, FakeProviders, FakeRuntime, START, library};

const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;

struct Kit {
    rt: Arc<FakeRuntime>,
    db: Db,
    source: SourceId,
    ids: Vec<TrackId>,
    providers: FakeProviders,
    platform: Arc<FakePlatform>,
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
                    kind: SourceKind::Subsonic,
                    name: "Collection".into(),
                    enabled: true,
                    priority: 0,
                    base_url: None,
                    username: None,
                    options: serde_json::json!({}),
                },
                START,
            ))
            .unwrap();
        let mut tracks = library(74, n);
        for (i, t) in tracks.iter_mut().enumerate() {
            t.title = format!("Song {i}");
            t.artists = vec![format!("Band {}", i % 24)];
            t.album = None;
            t.album_artist = None;
            t.genres = if i == 0 || i == 2 { vec!["Folk".into()] } else { vec![] };
            t.added_at = Some(START - (n - i) as i64 * DAY);
            if n >= 5_000 {
                t.genres = vec![format!("Genre {}", i % 17)];
                t.play_count = Some((i % 11) as u32);
                t.last_played_at = Some(START - (i % 200) as i64 * DAY);
            }
            t.cover_key = Some(format!("art-{i}"));
        }
        let repo = LibraryRepo::new(db.clone());
        let keyed = tracks.iter().map(|t| key_track(source, t, None)).collect();
        rt.block_on(repo.upsert(source, keyed)).unwrap();
        let items = tracks.into_iter().map(|t| t.item).collect();
        let ids = rt.block_on(repo.item_tracks(source, items)).unwrap();
        Self {
            rt,
            db,
            source,
            ids,
            providers: FakeProviders::new(vec![]),
            platform: FakePlatform::new(),
        }
    }

    fn cx(&self) -> Context<'_> {
        Context {
            db: &self.db,
            rt: self.rt.as_ref(),
            platform: self.platform.as_ref(),
            providers: &self.providers,
        }
    }

    fn play(&self, index: usize, at: i64) {
        let record = PlayRecord {
            track: self.ids[index],
            source: Some(self.source),
            started_at: at,
            played_ms: 480_000,
            completed: true,
            device: "desk".into(),
        };
        self.rt
            .block_on(StateRepo::new(self.db.clone()).record_play(record))
            .unwrap();
    }

    fn build(&self, kind: MixKind) -> Vec<TrackId> {
        self.rt.block_on(mixes::build(kind, &self.cx())).unwrap()
    }

    fn radio(&self) -> MixKind {
        MixKind::SongRadio { seed: self.ids[0] }
    }
}

struct Server {
    fake: FakeProvider,
    silent: bool,
}

impl MediaProvider for Server {
    fn source(&self) -> SourceId {
        self.fake.source()
    }
    fn kind(&self) -> SourceKind {
        SourceKind::Subsonic
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities::SIMILAR
    }
    fn health(&self) -> BoxFut<'_, Result<Health, CoreError>> {
        self.fake.health()
    }
    fn scan<'a>(
        &'a self,
        since: Option<SyncCursor>,
        sink: &'a mut dyn ScanSink,
    ) -> BoxFut<'a, Result<SyncCursor, CoreError>> {
        self.fake.scan(since, sink)
    }
    fn resolve<'a>(&'a self, item: &'a str, req: &'a StreamRequest) -> BoxFut<'a, Result<StreamSource, CoreError>> {
        self.fake.resolve(item, req)
    }
    fn similar<'a>(&'a self, item: &'a str, _: u32) -> BoxFut<'a, Result<Vec<SimilarItem>, CoreError>> {
        assert_eq!(item, "item-00000000");
        if self.silent {
            return Box::pin(std::future::pending());
        }
        Box::pin(async {
            Ok(vec![
                SimilarItem {
                    item: "absent".into(),
                    score: 1.0,
                },
                SimilarItem {
                    item: "item-00000119".into(),
                    score: 0.9,
                },
            ])
        })
    }
}

#[test]
fn song_radio() {
    let mut kit = Kit::new(160);
    kit.providers = FakeProviders::new(vec![Arc::new(Server {
        fake: FakeProvider::with(vec![]).id(kit.source),
        silent: false,
    })]);
    kit.play(0, START - HOUR);
    kit.play(3, START - HOUR + 240_000);
    let mut ids = kit.build(kit.radio());
    assert_eq!(ids[0], kit.ids[119]);
    assert!(ids[..10].contains(&kit.ids[2]), "genre");
    assert!(ids[..10].contains(&kit.ids[3]), "played together");
    assert!(
        ids[..10]
            .iter()
            .any(|id| kit.ids.iter().step_by(24).skip(1).any(|other| other == id))
    );
    assert!(!ids.contains(&kit.ids[0]));
    let cx = kit.cx();
    let session = Session {
        cx: &cx,
        seed: kit.ids[0],
        skipped: None,
    };
    while ids.len() < 130 {
        let more = kit.rt.block_on(mixes::extend(&session, &ids)).unwrap();
        assert!(!more.is_empty());
        ids.extend(more);
    }
    for (i, id) in ids.iter().enumerate() {
        assert!(!ids[i.saturating_sub(100)..i].contains(id));
        let artist = |track: &TrackId| kit.ids.iter().position(|song| song == track).unwrap() % 24;
        assert!(
            ids[i.saturating_sub(19)..i]
                .iter()
                .filter(|song| artist(song) == artist(id))
                .count()
                < 2
        );
    }
    let avoid = Session {
        skipped: Some(kit.ids[119]),
        ..session
    };
    let after_skip = kit.rt.block_on(mixes::extend(&avoid, &[])).unwrap();
    assert!(
        !after_skip
            .iter()
            .any(|id| kit.ids.iter().skip(23).step_by(24).any(|other| other == id))
    );
}

#[test]
fn silent_server_and_missing_capability() {
    let mut kit = Kit::new(30);
    let local = kit.build(kit.radio());
    let fake = Arc::new(
        FakeProvider::with(vec![])
            .id(kit.source)
            .capabilities(Capabilities::empty()),
    );
    kit.providers = FakeProviders::new(vec![fake.clone()]);
    assert_eq!(kit.build(kit.radio()), local);
    assert!(fake.calls().is_empty());
    kit.providers = FakeProviders::new(vec![Arc::new(Server {
        fake: FakeProvider::with(vec![]).id(kit.source),
        silent: true,
    })]);
    assert_eq!(kit.build(kit.radio()), local);
    assert_eq!(
        kit.rt.mono_ms(),
        0,
        "the local mix never waits out the provider timeout"
    );
}

#[test]
fn forgotten_favourites() {
    let kit = Kit::new(8);
    kit.rt
        .block_on(StateRepo::new(kit.db.clone()).set_state(
            kit.ids[..2].to_vec(),
            StateField::Liked { on: true },
            vec![],
            START,
        ))
        .unwrap();
    kit.play(0, START - 90 * DAY);
    kit.play(1, START - 89 * DAY);
    for i in 0..5 {
        kit.play(2, START - (95 + i) * DAY);
    }
    kit.play(3, START - 100 * DAY);
    let ids = kit.build(MixKind::ForgottenFavorites);
    assert_eq!(BTreeSet::from_iter(ids), BTreeSet::from([kit.ids[0], kit.ids[2]]));
}

#[test]
fn on_this_day() {
    let kit = Kit::new(8);
    // Jan 1 at UTC+05:30 includes part of Dec 31 UTC.
    kit.play(1, START - 365 * DAY - 5 * HOUR);
    kit.play(1, START - 365 * DAY);
    kit.play(2, START - 731 * DAY);
    kit.play(3, START - 365 * DAY - 6 * HOUR);
    kit.play(4, START);
    let ids = kit.build(MixKind::OnThisDay);
    assert_eq!(ids, [kit.ids[1], kit.ids[2]]);
}

#[test]
fn recently_added() {
    let kit = Kit::new(8);
    assert_eq!(
        kit.build(MixKind::RecentlyAdded),
        kit.ids.iter().rev().copied().collect::<Vec<_>>()
    );
}

#[test]
fn most_played() {
    let kit = Kit::new(8);
    kit.play(1, START);
    kit.play(2, START);
    kit.play(1, START - DAY);
    assert_eq!(kit.build(MixKind::MostPlayed), [kit.ids[1], kit.ids[2]]);
}

#[test]
fn for_you_learns_from_likes_and_plays_but_gives_recent_songs_a_break() {
    let kit = Kit::new(72);
    let repo = StateRepo::new(kit.db.clone());
    kit.rt
        .block_on(repo.set_state(vec![kit.ids[0]], StateField::Liked { on: true }, vec![], START))
        .unwrap();
    kit.play(1, START);
    kit.rt
        .block_on(repo.record_play(PlayRecord {
            track: kit.ids[24],
            source: Some(kit.source),
            started_at: START - 14 * DAY,
            played_ms: 1_000,
            completed: false,
            device: "desk".into(),
        }))
        .unwrap();

    let ids = kit.build(MixKind::ForYou);
    // Band 0 has one unskipped alternative. Band 1 comes from history, and Song 2 shares only a genre.
    assert!(ids.contains(&kit.ids[48]));
    assert!(ids.contains(&kit.ids[25]) || ids.contains(&kit.ids[49]));
    assert!(ids.contains(&kit.ids[2]));
    assert!(!ids.contains(&kit.ids[1]));
    assert!(!ids.contains(&kit.ids[24]));
    assert_eq!(ids.iter().collect::<BTreeSet<_>>().len(), ids.len());
    assert_eq!(ids, kit.build(MixKind::ForYou));
}

#[test]
fn for_you_does_not_recommend_because_of_a_rejected_favourite() {
    let kit = Kit::new(3);
    for days in 3..=5 {
        kit.play(0, START - days * DAY);
    }
    kit.rt
        .block_on(StateRepo::new(kit.db.clone()).set_state(
            vec![kit.ids[0]],
            StateField::Rating { stars: Some(1) },
            vec![],
            START,
        ))
        .unwrap();
    // Song 2 shares the rejected track's genre. Neither its plays nor its rating
    // should be presented as a positive reason to recommend that genre.
    let cards = kit.rt.block_on(mixes::list(&kit.cx())).unwrap();
    let card = cards.iter().find(|card| card.kind == MixKind::ForYou).unwrap();
    assert!(card.because.is_none());
    let ids = kit.build(card.kind);
    assert!(ids.contains(&kit.ids[2]));
    assert!(!ids.contains(&kit.ids[0]));
}

#[test]
fn for_you_rotates_even_when_one_of_two_songs_always_scores_higher() {
    let kit = Kit::new(2);
    kit.rt
        .block_on(StateRepo::new(kit.db.clone()).set_state(
            vec![kit.ids[0]],
            StateField::Liked { on: true },
            vec![],
            START,
        ))
        .unwrap();
    let first = kit.build(MixKind::ForYou);
    assert_eq!(first.len(), 1);
    kit.rt.advance_ms(18 * HOUR as u64);
    assert_eq!(kit.build(MixKind::ForYou), first);
    // The fake platform is UTC+05:30. Cross local midnight without crossing UTC midnight.
    kit.rt.advance_ms(HOUR as u64);
    let second = kit.build(MixKind::ForYou);
    assert_eq!(second.len(), 1);
    assert_ne!(first, second);
    kit.rt.advance_ms(DAY as u64);
    assert_eq!(kit.build(MixKind::ForYou), first);
}

#[test]
fn for_you_reserves_discovery_for_unknown_songs_and_spaces_their_artists() {
    let kit = Kit::new(72);
    // Three songs per band. The first is rated but has no recorded plays.
    let rated = &kit.ids[..24];
    kit.rt
        .block_on(StateRepo::new(kit.db.clone()).set_state(
            rated.to_vec(),
            StateField::Rating { stars: Some(5) },
            vec![],
            START,
        ))
        .unwrap();
    let ids = kit.build(MixKind::ForYou);
    assert_eq!(ids.len(), 24);
    assert!(ids.iter().skip(3).step_by(4).all(|id| !rated.contains(id)));
    for window in ids.windows(4) {
        let bands: BTreeSet<_> = window
            .iter()
            .map(|id| kit.ids.iter().position(|song| song == id).unwrap() % 24)
            .collect();
        assert_eq!(bands.len(), 4);
    }
}

#[test]
fn for_you_rechecks_playability_even_for_liked_songs() {
    let kit = Kit::new(2);
    let library = LibraryRepo::new(kit.db.clone());
    kit.rt
        .block_on(StateRepo::new(kit.db.clone()).set_state(
            kit.ids.clone(),
            StateField::Liked { on: true },
            vec![],
            START,
        ))
        .unwrap();
    kit.rt
        .block_on(library.missing(kit.source, vec!["item-00000000".into()], START))
        .unwrap();
    assert_eq!(kit.build(MixKind::ForYou), [kit.ids[1]]);
    kit.rt.block_on(library.set_enabled(kit.source, false)).unwrap();
    assert!(kit.build(MixKind::ForYou).is_empty());
}

#[test]
fn for_you_rotates_without_history_and_keeps_the_other_mixes() {
    let kit = Kit::new(80);
    let cards = kit.rt.block_on(mixes::list(&kit.cx())).unwrap();
    let card = cards.iter().find(|card| card.kind == MixKind::ForYou).unwrap();
    assert!(card.because.is_none());
    assert!(cards.iter().any(|card| card.kind == MixKind::RecentlyAdded));
    let ids = kit.build(card.kind);
    assert!(!ids.is_empty());
    assert_eq!(card.count as usize, ids.len());
    kit.rt.advance_ms(DAY as u64);
    assert_ne!(ids, kit.build(card.kind));
}

#[test]
fn mixes_stay_the_same_for_a_day() {
    let kit = Kit::new(80);
    kit.play(1, START);
    let first = kit.build(kit.radio());
    let cards = kit.rt.block_on(mixes::list(&kit.cx())).unwrap();
    assert!(cards.iter().any(|c| matches!(c.kind, MixKind::SongRadio { .. })));
    for card in &cards {
        assert!(card.because.as_ref().is_some_and(|name| !name.is_empty()));
        assert_eq!(card.count as usize, kit.build(card.kind).len());
        assert!(!card.covers.is_empty() && card.covers.len() <= 4);
    }
    kit.rt.advance_ms(18 * HOUR as u64);
    assert_eq!(first, kit.build(kit.radio()));
    assert_eq!(cards, kit.rt.block_on(mixes::list(&kit.cx())).unwrap());
    kit.rt.advance_ms(HOUR as u64);
    assert_ne!(first, kit.build(kit.radio()));
}

#[test]
fn vibe_radio_is_song_radio() {
    let kit = Kit::new(30);
    assert_eq!(
        kit.build(MixKind::VibeRadio { seed: kit.ids[0] }),
        kit.build(kit.radio())
    );
}

#[test]
fn small_library() {
    for n in [0, 8, 30] {
        let kit = Kit::new(n);
        let cards = kit.rt.block_on(mixes::list(&kit.cx())).unwrap();
        if n == 0 {
            assert!(cards.is_empty());
            continue;
        }
        assert!(!cards.is_empty());
        let radio = kit.build(kit.radio());
        assert!(!radio.is_empty() && radio.len() < n);
        for (i, card) in cards.iter().enumerate() {
            let ids = kit.build(card.kind);
            assert!(!ids.is_empty());
            for other in &cards[..i] {
                let earlier = kit.build(other.kind);
                let common = ids.iter().filter(|id| earlier.contains(id)).count();
                assert!(common * 5 < 4 * (ids.len() + earlier.len() - common));
            }
        }
        kit.rt
            .block_on(LibraryRepo::new(kit.db.clone()).set_enabled(kit.source, false))
            .unwrap();
        assert!(kit.rt.block_on(mixes::list(&kit.cx())).unwrap().is_empty());
    }
}

#[test]
fn bounded_mix_queries() {
    let kit = Kit::new(if cfg!(debug_assertions) { 5_000 } else { 50_000 });
    kit.play(3, START - 365 * DAY);
    let limit = Duration::from_millis(if cfg!(debug_assertions) { 300 } else { 100 });
    for kind in [
        kit.radio(),
        MixKind::RecentlyAdded,
        MixKind::MostPlayed,
        MixKind::ForgottenFavorites,
        MixKind::OnThisDay,
    ] {
        let start = Instant::now();
        let ids = kit.build(kind);
        let elapsed = start.elapsed();
        assert!(!ids.is_empty() && ids.len() <= 50);
        assert!(elapsed < limit, "{kind:?} took {elapsed:?}");
    }
}
