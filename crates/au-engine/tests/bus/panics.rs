//! One module breaks, and all others go on.

use std::future::ready;
use std::sync::Arc;

use au_contracts::engine::{
    EngineApi, Intent, LoginService, PlayTarget, Query, QueryResult, QueueEntry, SettingKey, SettingsIntent,
    SystemWarning,
};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::Track;
use au_contracts::platform::Network;
use au_contracts::provider::StreamSource;
use au_contracts::rt::{BoxFut, TaskHandle};
use au_engine::spine::{EngineCx, Event, Filled, Library, Modules, Part};
use serde_json::json;

use crate::{Kit, Seen, at_once, has_text, no_loop, read, toggle, write};

/// Breaks wherever it can: the handler of `practice`, the listener of `scrobble`, every answer, and what other modules
/// ask of `library` and `downloads`.
struct Fragile(Seen<Part>);

impl Modules for Fragile {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        if cx.part() != Part::Scrobble {
            return Filled.start(cx);
        }
        let mut events = cx.listen();
        Some(cx.spawn(async move {
            assert!(events.recv().await.is_none(), "over an event");
        }))
    }

    fn handle(&self, cx: EngineCx, _: Intent) -> BoxFut<'static, Result<(), CoreError>> {
        write(&self.0, cx.part());
        Box::pin(async move {
            assert!(cx.part() != Part::Practice, "over an intent");
            Ok(())
        })
    }

    fn answer(&self, _: EngineCx, _: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        panic!("before there is a future")
    }

    fn library(&self, _: &EngineCx) -> Arc<dyn Library> {
        Arc::new(FragileLibrary)
    }

    fn local<'a>(&'a self, _: &'a EngineCx, _: VersionId) -> BoxFut<'a, Option<StreamSource>> {
        Box::pin(async { panic!("over a version") })
    }
}

struct FragileLibrary;

impl Library for FragileLibrary {
    fn expand(&self, _: &PlayTarget) -> BoxFut<'_, Result<Vec<QueueEntry>, CoreError>> {
        Box::pin(ready(Ok(Vec::new())))
    }

    fn track(&self, _: TrackId) -> BoxFut<'_, Result<Track, CoreError>> {
        Box::pin(async { panic!("over a song") })
    }
}

#[test]
fn panicking_handler_is_contained() {
    let kit = Kit::new();
    let seen = Seen::<Part>::default();
    let engine = kit.engine(Fragile(seen.clone()));
    let broken = |names: &[&str]| {
        let failed = |name: &&str| SystemWarning::PartFailed { name: (*name).into() };
        let expected: Vec<SystemWarning> = names.iter().map(failed).collect();
        assert_eq!(engine.slices().system.borrow().warnings, expected);
    };
    let blamed = || at_once(engine.next_notice()).map(|notice| (notice.key, notice.args["part"].clone()));
    let off = |part: &str| Some(("spine.part-failed".to_owned(), part.to_owned()));
    assert!(has_text("spine.part-failed"));

    // Over an intent.
    for intent in [no_loop(), no_loop(), toggle()] {
        engine.dispatch(intent);
    }
    kit.rt.run_until_idle();
    assert_eq!(
        read(&seen),
        [Part::Practice, Part::Playback],
        "once was enough, and the player goes on"
    );
    assert_eq!([blamed(), blamed(), blamed()], [off("practice"), off("practice"), None]);
    broken(&["practice"]);

    // In its listener. It gets no intents any more either, unlike the other module of this domain.
    engine.cx(Part::Playback).emit(Event::QueueEnded);
    kit.rt.run_until_idle();
    broken(&["practice", "scrobble"]);
    engine.dispatch(Intent::Settings(SettingsIntent::Logout {
        service: LoginService::LastFm,
    }));
    engine.dispatch(Intent::Settings(SettingsIntent::Set {
        key: SettingKey::PlaybackAutoplay,
        value: json!(true),
    }));
    kit.rt.run_until_idle();
    assert_eq!((read(&seen), blamed()), (vec![Part::Settings], off("scrobble")));

    // Over a question of a screen.
    for _ in 0..2 {
        let failed = kit.rt.block_on(engine.query(Query::Playlists));
        assert_eq!(failed.unwrap_err().code, ErrorCode::Internal);
    }
    broken(&["practice", "scrobble", "query"]);

    // Over a question of another module, which goes on without an answer.
    let player = engine.cx(Part::Playback);
    let library = player.library();
    let liked = || kit.rt.block_on(library.expand(&PlayTarget::Liked));
    assert_eq!(liked(), Ok(Vec::new()));
    let song = kit.rt.block_on(library.track(TrackId(1)));
    assert_eq!(song.unwrap_err().code, ErrorCode::Internal);
    assert_eq!(liked().unwrap_err().code, ErrorCode::Internal, "it stays off");
    assert_eq!(kit.rt.block_on(player.local(VersionId(1))), None);
    broken(&["practice", "scrobble", "query", "library", "downloads"]);

    // All others are still there.
    engine.dispatch(toggle());
    kit.platform.set_network(Network::Offline);
    kit.rt.run_until_idle();
    assert_eq!(read(&seen), [Part::Playback]);
    assert_eq!(engine.slices().system.borrow().network, Network::Offline);
}
