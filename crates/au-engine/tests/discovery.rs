//! Exercise discovery through the real query router, player, queue and settings.
#![cfg(test)]

use std::collections::BTreeSet;
use std::sync::Arc;

use au_contracts::engine::{
    EngineApi, Intent, ItemOrigin, MixKind, PlayStatus, PlayTarget, PlaybackIntent, Query, QueryResult, QueueIntent,
    SettingKey, SettingsIntent, Start,
};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, START, library};

struct Player {
    rt: Arc<FakeRuntime>,
    audio: Arc<FakeAudio>,
    engine: Engine,
    ids: Vec<TrackId>,
}

impl Player {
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
        let config = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Songs".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        };
        let source = rt.block_on(SourceRepo::new(db.clone()).add(config, START)).unwrap();
        let mut tracks = library(4, 100);
        for (i, track) in tracks.iter_mut().enumerate() {
            track.title = format!("Track {i}");
            track.artists = vec![format!("Group {}", (i / 2).min(45))];
            track.genres.clear();
        }
        let repo = LibraryRepo::new(db.clone());
        let keyed = tracks.iter().map(|t| key_track(source, t, None)).collect();
        rt.block_on(repo.upsert(source, keyed)).unwrap();
        let items = tracks.iter().map(|t| t.item.clone()).collect();
        let ids = rt.block_on(repo.item_tracks(source, items)).unwrap();
        let audio = FakeAudio::new(rt.clone());
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: Some(db),
            net: None,
            audio: audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
        .build();
        rt.block_on(engine.ready());
        rt.run_until_idle();
        engine
            .cx(Part::Playback)
            .providers
            .put(Arc::new(FakeProvider::with(tracks).id(source)));
        Self { rt, audio, engine, ids }
    }

    fn send(&self, intent: Intent) {
        self.engine.dispatch(intent);
        self.rt.run_until_idle();
    }

    fn play(&self, what: PlayTarget) {
        self.send(Intent::Queue(QueueIntent::Play {
            what,
            start: Start::First,
            shuffle: None,
        }));
        assert_eq!(self.engine.slices().playback.borrow().status, PlayStatus::Playing);
    }

    fn finish(&self) {
        self.audio.finish_current();
        self.rt.run_until_idle();
    }

    fn autoplay(&self, on: bool) {
        self.send(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::PlaybackAutoplay,
            value: serde_json::json!(on),
        }));
    }
}

#[test]
fn radio_refills() {
    let player = Player::new();
    let QueryResult::Mixes(cards) = player.rt.block_on(player.engine.query(Query::Mixes)).unwrap() else {
        panic!("expected mixes");
    };
    let radio = cards
        .iter()
        .find(|c| matches!(c.kind, MixKind::SongRadio { .. }))
        .unwrap();
    player.play(PlayTarget::Mix(radio.kind));
    let queue = &player.engine.slices().queue;
    let first = queue.borrow().count;
    assert_eq!(first, radio.count);
    assert!(first > 6);
    for _ in 0..first - 7 {
        player.finish();
    }
    assert_eq!(queue.borrow().count, first);
    assert_eq!(queue.borrow().next.len(), 6);
    player.finish();
    assert!(queue.borrow().count > first);
    assert!(
        queue
            .borrow()
            .next
            .iter()
            .all(|song| song.origin == ItemOrigin::Context)
    );
    let QueryResult::Queue(page) = player
        .rt
        .block_on(player.engine.query(Query::Queue {
            queue: None,
            offset: 0,
            limit: 100,
        }))
        .unwrap()
    else {
        panic!("expected queue");
    };
    let unique: BTreeSet<_> = page.items.iter().map(|song| song.track).collect();
    assert_eq!(unique.len(), page.items.len());

    // Starting ordinary playback of the exact same songs must end the radio session.
    player.play(PlayTarget::Tracks(
        page.items.iter().take(6).map(|song| song.track).collect(),
    ));
    player.finish();
    assert_eq!(queue.borrow().count, 6);
}

#[test]
fn early_skip_steers_the_next_batch() {
    for heard in [19_999, 20_000] {
        let player = Player::new();
        let group = &player.ids[90..];
        player.play(PlayTarget::Mix(MixKind::SongRadio { seed: group[0] }));
        let queue = &player.engine.slices().queue;
        let initial = queue.borrow().count;
        assert!(group.contains(&queue.borrow().current.as_ref().unwrap().track));
        player.rt.advance_ms(heard);
        player.audio.report_position();
        player.send(Intent::Playback(PlaybackIntent::Next));
        for _ in 0..initial - 7 {
            player.finish();
        }
        let queue = queue.borrow();
        assert!(queue.count > initial);
        let same_artist = queue.next.iter().skip(5).any(|item| group.contains(&item.track));
        assert_eq!(same_artist, heard >= 20_000);
    }
}

#[test]
fn play_on_empty_queue_draws_without_repeats_by_default() {
    let player = Player::new();
    player.send(Intent::Playback(PlaybackIntent::Play));
    let mut heard = BTreeSet::new();
    for _ in 0..player.ids.len() {
        let song = player.engine.slices().queue.borrow().current.clone().unwrap();
        assert_eq!(song.origin, ItemOrigin::Autoplay);
        assert!(heard.insert(song.track));
        player.finish();
    }
    assert_eq!(player.engine.slices().playback.borrow().status, PlayStatus::Idle);
}

#[test]
fn autoplay_continues() {
    let player = Player::new();
    player.autoplay(false);
    let queue = &player.engine.slices().queue;
    let target = PlayTarget::Tracks(vec![player.ids[4], player.ids[0]]);
    player.play(target.clone());
    player.finish();
    player.finish();
    assert_eq!(queue.borrow().count, 2);
    assert_eq!(player.engine.slices().playback.borrow().status, PlayStatus::Idle);

    player.autoplay(true);
    player.play(target);
    assert_eq!(queue.borrow().count, 2, "one more chosen song remains");
    player.finish();
    player.finish();
    let item = queue.borrow().current.clone().unwrap();
    assert_eq!(item.origin, ItemOrigin::Autoplay);
    assert!(![player.ids[4], player.ids[0]].contains(&item.track));
    assert_eq!(player.engine.slices().playback.borrow().status, PlayStatus::Playing);
    player.autoplay(false);
    assert!(queue.borrow().next.is_empty());
    player.finish();
    assert_eq!(player.engine.slices().playback.borrow().status, PlayStatus::Idle);
    player.play(PlayTarget::Tracks(vec![player.ids[5]]));
    player.finish();
    assert_eq!(queue.borrow().count, 1);
    assert_eq!(player.engine.slices().playback.borrow().status, PlayStatus::Idle);
}

#[test]
fn stop_after_current_prevents_autoplay() {
    let player = Player::new();
    player.play(PlayTarget::Tracks(vec![player.ids[0]]));
    let queue = &player.engine.slices().queue;
    assert_eq!(queue.borrow().next[0].origin, ItemOrigin::Autoplay);
    player.send(Intent::Playback(PlaybackIntent::StopAfterCurrent { on: true }));
    assert!(queue.borrow().next.is_empty());
    player.autoplay(false);
    player.autoplay(true);
    player.finish();
    assert_eq!(queue.borrow().count, 1);
    assert_eq!(player.engine.slices().playback.borrow().status, PlayStatus::Idle);
}
