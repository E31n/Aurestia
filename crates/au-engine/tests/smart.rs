//! Save, preview and play through the public engine.
#![cfg(test)]

use std::sync::Arc;
use std::task::{Context, Waker};

use au_contracts::engine::{
    EngineApi, Intent, LibraryIntent, PlayTarget, PlaylistIntent, Query, QueryResult, QueueIntent, Rule, RuleField,
    RuleOp, RuleValue, SmartRules, Start, TrackFilter, TrackPage, TrackSort, TrackSortKey,
};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{PlaylistId, SourceId, TrackId};
use au_contracts::model::Playlist;
use au_contracts::provider::{SourceConfig, SourceKind};
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, START, library};

struct Kit {
    rt: Arc<FakeRuntime>,
    engine: Engine,
    songs: Vec<TrackId>,
}

impl Kit {
    fn new() -> Self {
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
                    name: "Collection".into(),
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
        let mut tracks = library(25, 4);
        for (i, track) in tracks.iter_mut().enumerate() {
            track.title = format!("Song {i}");
            track.cover_key = Some(format!("cover-{i}"));
            track.duration_ms = 120_000 + i as u32;
        }
        let repo = LibraryRepo::new(db.clone());
        let keyed = tracks.iter().map(|t| key_track(source, t, None)).collect();
        rt.block_on(repo.upsert(source, keyed)).unwrap();
        let songs = rt
            .block_on(repo.item_tracks(source, tracks.iter().map(|t| t.item.clone()).collect()))
            .unwrap();
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: Some(db),
            net: None,
            audio: FakeAudio::new(rt.clone()),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        engine
            .cx(Part::Library)
            .providers
            .put(Arc::new(FakeProvider::with(tracks).id(source)));
        rt.run_until_idle();
        Self { rt, engine, songs }
    }

    fn dispatch(&self, intent: Intent) {
        self.engine.dispatch(intent);
        self.rt.run_until_idle();
    }

    fn save(&self, id: Option<PlaylistId>, name: &str, rules: SmartRules) {
        self.dispatch(Intent::Playlist(PlaylistIntent::SaveSmart {
            id,
            name: name.into(),
            rules,
        }));
    }

    fn list(&self, name: &str) -> Playlist {
        let QueryResult::Playlists(lists) = self.rt.block_on(self.engine.query(Query::Playlists)).unwrap() else {
            panic!("expected playlists");
        };
        lists.into_iter().find(|p| p.name == name).unwrap()
    }

    fn items(&self, id: PlaylistId) -> TrackPage {
        let query = Query::PlaylistItems {
            id,
            offset: 0,
            limit: 500,
        };
        let QueryResult::Tracks(page) = self.rt.block_on(self.engine.query(query)).unwrap() else {
            panic!("expected songs");
        };
        page
    }
}

fn set(field: RuleField, value: RuleValue) -> SmartRules {
    SmartRules {
        match_all: true,
        rules: vec![Rule {
            field,
            op: RuleOp::Is,
            value,
            negate: false,
        }],
        sort: TrackSort {
            by: TrackSortKey::Duration,
            descending: true,
        },
        limit: Some(2),
    }
}

#[test]
fn saved_and_played() {
    let k = Kit::new();
    let rules = set(RuleField::Liked, RuleValue::Flag(false));
    k.save(None, "Long", rules.clone());
    assert!(
        k.engine
            .next_request()
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    let p = k.list("Long");
    assert_eq!(p.rules, Some(rules));
    assert_eq!((p.track_count, p.duration_ms), (2, 240_005));
    let page = k.items(p.id);
    let expected = [k.songs[3], k.songs[2]];
    assert_eq!(page.items.iter().map(|t| t.id).collect::<Vec<_>>(), expected);
    k.dispatch(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Playlist(p.id),
        start: Start::First,
        shuffle: None,
    }));
    let query = Query::Queue {
        queue: None,
        offset: 0,
        limit: 50,
    };
    let QueryResult::Queue(queue) = k.rt.block_on(k.engine.query(query)).unwrap() else {
        panic!("expected queue");
    };
    assert_eq!(queue.items.iter().map(|t| t.track).collect::<Vec<_>>(), expected);
    assert_eq!(
        k.engine.slices().playback.borrow().track.as_ref().unwrap().id,
        expected[0]
    );
    k.save(
        Some(p.id),
        "One",
        set(RuleField::Title, RuleValue::Text("Song 1".into())),
    );
    assert_eq!(k.list("One").id, p.id);
    assert_eq!(k.items(p.id).items[0].id, k.songs[1]);
}

#[test]
fn preview_counts() {
    let k = Kit::new();
    let query = |rules| Query::Tracks {
        filter: TrackFilter::Rules(rules),
        sort: TrackSort::default(),
        offset: 0,
        limit: 1,
    };
    let q = query(set(RuleField::Liked, RuleValue::Flag(false)));
    let QueryResult::Tracks(page) = k.rt.block_on(k.engine.query(q)).unwrap() else {
        panic!("expected preview");
    };
    assert_eq!((page.total, page.items.len()), (2, 1));
    assert_eq!(page.items[0].id, k.songs[2]);
    let bad = query(set(RuleField::Liked, RuleValue::Days(2)));
    let error = k.rt.block_on(k.engine.query(bad)).unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert!(error.message.contains("Liked"));
}

#[test]
fn screen_and_queue_agree_on_daily_order() {
    let k = Kit::new();
    let sort = TrackSort {
        by: TrackSortKey::Random,
        descending: false,
    };
    let mut rules = set(RuleField::Liked, RuleValue::Flag(false));
    rules.sort = sort;
    for filter in [TrackFilter::All, TrackFilter::Rules(rules)] {
        let query = Query::Tracks {
            filter: filter.clone(),
            sort,
            offset: 0,
            limit: 50,
        };
        let QueryResult::Tracks(page) = k.rt.block_on(k.engine.query(query)).unwrap() else {
            panic!("expected tracks");
        };
        let what = PlayTarget::List { filter, sort };
        let library = k.engine.cx(Part::Library).library();
        let entries = k.rt.block_on(library.expand(&what)).unwrap();
        assert_eq!(entries.len(), page.total as usize);
        assert_eq!(
            entries.iter().map(|entry| entry.track).collect::<Vec<_>>(),
            page.items.iter().map(|t| t.id).collect::<Vec<_>>()
        );
    }
}

#[test]
fn follows_a_like() {
    let k = Kit::new();
    k.save(None, "Hearts", set(RuleField::Liked, RuleValue::Flag(true)));
    let p = k.list("Hearts");
    assert_eq!(k.items(p.id).total, 0);
    let revision = k.engine.slices().library.borrow().revision;
    for &song in &k.songs[..2] {
        k.dispatch(Intent::Library(LibraryIntent::SetLiked {
            what: PlayTarget::Tracks(vec![song]),
            on: true,
        }));
    }
    assert!(k.engine.slices().library.borrow().revision > revision);
    assert_eq!(k.list("Hearts").track_count, 0);
    let pending = k.engine.slices().library.borrow().revision;
    k.rt.advance_ms(1_000);
    assert!(k.engine.slices().library.borrow().revision > pending);
    let page = k.items(p.id);
    assert_eq!(page.total, 2);
    let p = k.list("Hearts");
    assert_eq!((p.track_count, p.duration_ms), (2, 240_001));
    assert!(p.cover.is_some());
    assert_eq!(p.cover, page.items[0].cover);
}

#[test]
fn loops_are_refused() {
    let k = Kit::new();
    let original = set(RuleField::Liked, RuleValue::Flag(false));
    k.save(None, "A", original.clone());
    let a = k.list("A").id;
    k.save(None, "B", set(RuleField::InPlaylist, RuleValue::Id(a.0)));
    let b = k.list("B").id;
    k.save(Some(a), "Loop", set(RuleField::InPlaylist, RuleValue::Id(b.0)));
    assert_eq!(k.rt.block_on(k.engine.next_notice()).key, "spine.conflict");
    assert_eq!(k.list("A").rules, Some(original));
    assert_eq!(k.items(b).total, 2);
}

#[test]
fn a_manual_playlist_cannot_be_overwritten() {
    let k = Kit::new();
    k.dispatch(Intent::Playlist(PlaylistIntent::Create {
        name: "Manual".into(),
        what: Some(PlayTarget::Tracks(vec![k.songs[0]])),
        source: None,
    }));
    let p = k.list("Manual");
    k.save(Some(p.id), "Oops", set(RuleField::Liked, RuleValue::Flag(false)));
    assert_eq!(k.rt.block_on(k.engine.next_notice()).key, "spine.invalid-input");
    assert_eq!(k.list("Manual"), p);
    assert_eq!(k.items(p.id).items[0].id, k.songs[0]);
}
