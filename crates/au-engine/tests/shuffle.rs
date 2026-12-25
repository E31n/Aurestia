//! Changing shuffle rules while the same song keeps playing.
#![cfg(test)]

use std::sync::Arc;

use au_contracts::engine::{
    EngineApi, Intent, PlayTarget, PlaybackIntent, QueueIntent, QueueSlice, SettingKey, SettingsIntent, ShuffleMode,
    ShuffleRules, Start,
};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::provider::{SourceConfig, SourceKind};
use au_engine::spine::Part;
use au_engine::{Engine, EngineBuilder};
use au_library::matching::key_track;
use au_store::db::{Db, DbConfig, DbLocation};
use au_store::library::LibraryRepo;
use au_store::sources::SourceRepo;
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeProvider, FakeRuntime, START, library};

struct Kit {
    rt: Arc<FakeRuntime>,
    engine: Engine,
    ids: Vec<TrackId>,
}

impl Kit {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        let config = DbConfig {
            location: DbLocation::Memory,
            readers: 1,
        };
        let db = rt.block_on(Db::open(config, rt.clone())).expect("database");
        let source = SourceConfig {
            id: SourceId(0),
            kind: SourceKind::Local,
            name: "Songs".into(),
            enabled: true,
            priority: 0,
            base_url: None,
            username: None,
            options: serde_json::json!({}),
        };
        let id = rt
            .block_on(SourceRepo::new(db.clone()).add(source, START))
            .expect("source");
        let mut tracks = library(17, 6);
        for (i, track) in tracks.iter_mut().enumerate() {
            track.title = format!("Song {i}");
            track.duration_ms = (i as u32 + 1) * 30_000;
        }
        let repo = LibraryRepo::new(db.clone());
        let keyed = tracks.iter().map(|track| key_track(id, track, None)).collect();
        rt.block_on(repo.upsert(id, keyed)).expect("songs");
        let items = tracks.iter().map(|track| track.item.clone()).collect();
        let ids = rt.block_on(repo.item_tracks(id, items)).expect("track ids");
        let engine = EngineBuilder {
            rt: rt.clone(),
            platform: FakePlatform::new(),
            files: FakeFiles::new(),
            db: Some(db),
            net: None,
            audio: FakeAudio::new(rt.clone()),
            factories: Default::default(),
            hooks: Default::default(),
        }
        .build();
        rt.block_on(engine.ready());
        rt.run_until_idle();
        engine
            .cx(Part::Playback)
            .providers
            .put(Arc::new(FakeProvider::with(tracks).id(id)));
        Self { rt, engine, ids }
    }

    fn send(&self, intent: Intent) {
        self.engine.dispatch(intent);
        self.rt.run_until_idle();
    }

    fn rules(&self, skip_under_s: u16) {
        let rules = ShuffleRules {
            skip_under_s,
            ..ShuffleRules::default()
        };
        self.send(Intent::Settings(SettingsIntent::Set {
            key: SettingKey::ShuffleRules,
            value: serde_json::json!(rules),
        }));
    }

    fn queue(&self) -> Arc<QueueSlice> {
        self.engine.slices().queue.borrow().clone()
    }
}

#[test]
fn shuffle_follows_its_rules() {
    let kit = Kit::new();
    kit.rules(90);
    kit.send(Intent::Queue(QueueIntent::Play {
        what: PlayTarget::Tracks(kit.ids.clone()),
        start: Start::Song { id: kit.ids[0] },
        shuffle: Some(ShuffleMode::Smart),
    }));
    let queue = kit.queue();
    assert_eq!(queue.current.as_ref().expect("chosen").track, kit.ids[0]);
    assert_eq!(queue.count, 5);
    assert!(queue.next.iter().all(|song| song.duration_ms >= 90_000));

    kit.send(Intent::Playback(PlaybackIntent::Next));
    let before = kit.queue();
    assert_eq!(before.place, Some(1));
    kit.rules(150);
    let after = kit.queue();
    assert_eq!(after.current, before.current);
    assert_eq!(after.place, before.place);
    assert!(after.revision > before.revision);
    assert!(after.next.iter().all(|song| song.duration_ms >= 150_000));
    assert_eq!(
        after.next.len(),
        before.next.iter().filter(|song| song.duration_ms >= 150_000).count()
    );

    kit.rules(0);
    assert_eq!(kit.queue().count, 6);
    assert_eq!(kit.queue().current, before.current);
    assert!(kit.queue().next.iter().all(|song| song.track != kit.ids[0]));
    let switch = |mode| kit.send(Intent::Queue(QueueIntent::SetShuffle { mode }));
    switch(ShuffleMode::Off);
    kit.rules(90);
    assert_eq!(kit.queue().count, 6);
    switch(ShuffleMode::Smart);
    assert_eq!(kit.queue().place, Some(0));
    assert_eq!(kit.queue().current, before.current);
    assert_eq!(kit.queue().count, 4);
    kit.rt.block_on(kit.engine.shutdown());
}
