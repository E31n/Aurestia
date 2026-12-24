//! For those who fill the modules: all of this works with nothing but an `EngineCx`.

use std::collections::BTreeMap;
use std::future::ready;
use std::sync::{Arc, Mutex};

use au_contracts::audio::MixPlan;
use au_contracts::engine::{EngineApi, Intent, MixKind, SmartRules, ThemeIntent, TrackSort};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId, VersionId};
use au_contracts::model::Track;
use au_contracts::provider::{Providers, StreamSource};
use au_contracts::rt::{BoxFut, TaskHandle};
use au_contracts::theme::ThemeMode;
use au_engine::spine::{EngineCx, Event, Filled, Modules, Part, unfilled};
use au_testkit::FakeProvider;
use serde_json::Value;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::{Kit, Seen, at_once, read, write};

/// Stands in the place of `theme` and leaves the others alone. A real one has the same lines in its folder.
struct Throwaway;

/// What it remembers: how often each song was played.
#[derive(Default)]
struct Plays(Mutex<BTreeMap<TrackId, u32>>);

async fn count(cx: EngineCx, mut events: UnboundedReceiver<Event>) {
    while let Some(event) = events.recv().await {
        if let Event::PlayEnded { track, .. } = event {
            *cx.state::<Plays>().0.lock().unwrap().entry(track).or_default() += 1;
        }
    }
}

async fn handle(cx: EngineCx, intent: ThemeIntent) -> Result<(), CoreError> {
    match intent {
        ThemeIntent::SetMode { mode } => cx.slices.theme.update(|theme| theme.mode = mode),
        ThemeIntent::SetContrast { percent } if percent > 100 => {
            return Err(CoreError::new(ErrorCode::InvalidInput, "more than all of it"));
        }
        ThemeIntent::SetContrast { percent } => cx.slices.theme.update(|theme| theme.contrast = percent),
        _ => return unfilled(),
    }
    Ok(())
}

impl Modules for Throwaway {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        match cx.part() {
            Part::Theme => Some(cx.spawn(count(cx.clone(), cx.listen()))),
            _ => Filled.start(cx),
        }
    }

    fn handle(&self, cx: EngineCx, intent: Intent) -> BoxFut<'static, Result<(), CoreError>> {
        match intent {
            Intent::Theme(intent) => Box::pin(handle(cx, intent)),
            other => Filled.handle(cx, other),
        }
    }
}

#[test]
fn a_module_needs_only_its_own_folder() {
    let kit = Kit::new();
    let engine = kit.engine(Throwaway);
    for intent in [
        ThemeIntent::SetMode {
            mode: ThemeMode::Amoled,
        },
        ThemeIntent::SetContrast { percent: 30 },
        ThemeIntent::SetContrast { percent: 130 },
    ] {
        engine.dispatch(Intent::Theme(intent));
    }
    kit.rt.run_until_idle();
    let theme = engine.slices().theme.borrow().clone();
    assert_eq!((theme.mode, theme.contrast), (ThemeMode::Amoled, 30));
    let notice = at_once(engine.next_notice()).unwrap();
    assert_eq!(notice.key, "spine.invalid-input");

    let cx = engine.cx(Part::Theme);
    for (play, track) in (1..).zip([5, 6, 5]) {
        cx.emit(Event::PlayEnded {
            play,
            track: TrackId(track),
            version: VersionId(1),
            started_at: 0,
            heard_ms: 1000,
            completed: true,
        });
    }
    kit.rt.run_until_idle();
    let plays = cx.state::<Plays>().0.lock().unwrap().clone();
    assert_eq!(plays, BTreeMap::from([(TrackId(5), 2), (TrackId(6), 1)]));

    // A source that one module puts in is there for all.
    cx.providers.put(Arc::new(FakeProvider::with(vec![]).id(SourceId(3))));
    let player = engine.cx(Part::Playback);
    assert!(player.providers.get(SourceId(3)).is_some());
    cx.providers.remove(SourceId(3));
    assert!(player.providers.enabled().is_empty());
}

/// Answers what modules ask each other, and writes down who was asked.
struct Asked(Seen<Part>);

impl Modules for Asked {
    fn plan<'a>(&'a self, cx: &'a EngineCx, _: &'a Track, _: &'a Track) -> BoxFut<'a, Option<MixPlan>> {
        write(&self.0, cx.part());
        Box::pin(ready(None))
    }

    fn local<'a>(&'a self, cx: &'a EngineCx, _: VersionId) -> BoxFut<'a, Option<StreamSource>> {
        write(&self.0, cx.part());
        Box::pin(ready(Some(StreamSource::Blob { key: "copy".into() })))
    }

    fn more<'a>(&'a self, cx: &'a EngineCx, heard: &'a [TrackId]) -> BoxFut<'a, Vec<TrackId>> {
        write(&self.0, cx.part());
        Box::pin(ready(heard.to_vec()))
    }

    fn mix<'a>(&'a self, cx: &'a EngineCx, _: MixKind) -> BoxFut<'a, Result<Vec<TrackId>, CoreError>> {
        write(&self.0, cx.part());
        Box::pin(ready(Ok(vec![TrackId(2)])))
    }

    fn matching<'a>(
        &'a self,
        cx: &'a EngineCx,
        _: &'a SmartRules,
        _: TrackSort,
    ) -> BoxFut<'a, Result<Vec<TrackId>, CoreError>> {
        write(&self.0, cx.part());
        Box::pin(ready(Ok(vec![TrackId(3)])))
    }
}

#[test]
fn modules_ask_each_other() {
    let examples = include_str!("../../../au-contracts/tests/golden/model.json");
    let mut examples: Value = serde_json::from_str(examples).unwrap();
    let song: Track = serde_json::from_value(examples["Track"][0].take()).unwrap();
    let rules = SmartRules {
        match_all: true,
        rules: Vec::new(),
        sort: TrackSort::default(),
        limit: None,
    };

    let kit = Kit::new();
    let seen = Seen::<Part>::default();
    let engine = kit.engine(Asked(seen.clone()));
    let player = engine.cx(Part::Playback);
    assert_eq!(kit.rt.block_on(player.plan(&song, &song)), None);
    let copy = kit.rt.block_on(player.local(VersionId(1)));
    assert_eq!(copy, Some(StreamSource::Blob { key: "copy".into() }));
    assert_eq!(kit.rt.block_on(player.more(&[TrackId(1)])), [TrackId(1)]);
    assert_eq!(kit.rt.block_on(player.mix(MixKind::MostPlayed)), Ok(vec![TrackId(2)]));
    let matching = kit.rt.block_on(player.matching(&rules, TrackSort::default()));
    assert_eq!(matching, Ok(vec![TrackId(3)]));
    let asked = [
        Part::Automix,
        Part::Downloads,
        Part::Discovery,
        Part::Discovery,
        Part::Discovery,
    ];
    assert_eq!(read(&seen), asked);
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn builds_in_no_time() {
    let builds = (0..5).map(|_| {
        let kit = Kit::new();
        let builder = kit.builder();
        let began = std::time::Instant::now();
        let engine = builder.build();
        let took = began.elapsed();
        assert_eq!((engine.next_seek_sequence(), engine.next_seek_sequence()), (1, 2));
        took
    });
    let fastest = builds.min().unwrap(); // the others may have had to share the computer
    assert!(fastest.as_micros() < 5000, "{fastest:?}");
}
