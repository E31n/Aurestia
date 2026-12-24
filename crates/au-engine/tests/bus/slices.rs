//! What the screens see: slices, frames, notices and requests.

use std::sync::Arc;
use std::task::{Context, Waker};

use au_contracts::engine::{EngineApi, LibrarySlice, Notice, NoticeLevel, SystemWarning, UiRequest};
use au_contracts::error::CoreError;
use au_contracts::ids::UnixMs;
use au_contracts::platform::{Battery, Dirs, Network, Platform, SecretStore};
use au_contracts::rt::{BoxFut, MaybeSend, Runtime};
use au_contracts::widget::{Node, WidgetFrame};
use au_engine::EngineBuilder;
use au_engine::spine::{Part, notice};
#[cfg(not(target_family = "wasm"))]
use au_store::db::{Db, DbConfig, DbLocation};
use tokio::sync::watch;

use crate::intents::Owners;
use crate::{Kit, Seen, at_once, read, write};

#[test]
fn unchanged_slice_is_not_published() {
    let kit = Kit::new();
    let engine = kit.builder().build();
    let slices = engine.cx(Part::Library).slices;
    let mut library = engine.slices().library.clone();
    let seven = LibrarySlice {
        tracks: 7,
        ..LibrarySlice::default()
    };
    slices.library.set(seven);
    assert!(library.has_changed().unwrap());
    assert_eq!(**library.borrow_and_update(), seven);
    slices.library.set(seven);
    slices.library.update(|library| library.tracks = 7);
    assert!(!library.has_changed().unwrap(), "nobody is woken for nothing");
    slices.library.update(|library| library.revision += 1);
    assert!(library.has_changed().unwrap());
    let after = **library.borrow();
    assert_eq!((after.tracks, after.revision), (7, 1), "the rest stays");
}

#[test]
fn system_slice_follows_platform() {
    let kit = Kit::new();
    kit.platform.set_network(Network::Offline);
    let engine = kit.builder().build();
    let system = engine.slices().system.clone();
    let now = || {
        let system = system.borrow();
        (system.network, system.battery, system.warnings.clone())
    };
    assert_eq!(now(), (Network::Offline, None, vec![]), "right from the first moment");
    assert!(!system.borrow().version.is_empty());

    let battery = Some(Battery {
        percent: 40,
        charging: false,
    });
    kit.platform.set_network(Network::Metered);
    kit.platform.set_battery(battery);
    kit.platform.warn(vec![SystemWarning::SecretsInFile]);
    kit.rt.run_until_idle();
    assert_eq!(now(), (Network::Metered, battery, vec![SystemWarning::SecretsInFile]));

    engine.cx(Part::Library).warn(SystemWarning::DatabaseRebuilt);
    assert_eq!(now().2, [SystemWarning::SecretsInFile, SystemWarning::DatabaseRebuilt]);
    kit.platform.warn(vec![]);
    kit.rt.run_until_idle();
    assert_eq!(now().2, [SystemWarning::DatabaseRebuilt], "the engine's own stay");
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn replaced_database_stays_in_the_warnings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("music.db");
    std::fs::write(&path, "no database").unwrap();
    let kit = Kit::new();
    let config = DbConfig {
        location: DbLocation::File(path),
        readers: 1,
    };
    let warnings = || {
        let db = Some(kit.rt.block_on(Db::open(config.clone(), kit.rt.clone())).unwrap());
        let engine = EngineBuilder { db, ..kit.builder() }.build();
        kit.rt.run_until_idle();
        engine.slices().system.borrow().warnings.clone()
    };
    assert_eq!(warnings(), [SystemWarning::DatabaseRebuilt]);
    assert_eq!(warnings(), [], "only until the next start");
}

/// A device that says something once and never again: nobody is at the other end of its channels.
struct Mute(Arc<dyn Platform>);

impl Platform for Mute {
    fn dirs(&self) -> Dirs {
        self.0.dirs()
    }
    fn device_name(&self) -> String {
        self.0.device_name()
    }
    fn secrets(&self) -> Arc<dyn SecretStore> {
        self.0.secrets()
    }
    fn network(&self) -> watch::Receiver<Network> {
        watch::channel(Network::Metered).1
    }
    fn battery(&self) -> watch::Receiver<Option<Battery>> {
        watch::channel(None).1
    }
    fn utc_offset_min(&self, at: UnixMs) -> i32 {
        self.0.utc_offset_min(at)
    }
    fn warnings(&self) -> watch::Receiver<Vec<SystemWarning>> {
        watch::channel(Vec::new()).1
    }
    fn read_chosen<'a>(&'a self, path: &'a str, max_bytes: u64) -> BoxFut<'a, Result<Vec<u8>, CoreError>> {
        self.0.read_chosen(path, max_bytes)
    }
}

#[test]
fn a_mute_device_keeps_nobody_busy() {
    let kit = Kit::new();
    let engine = EngineBuilder {
        platform: Arc::new(Mute(kit.platform.clone())),
        ..kit.builder()
    }
    .build();
    kit.rt.run_until_idle(); // would never come back
    assert_eq!(engine.slices().system.borrow().network, Network::Metered);
}

#[test]
fn frames_are_separate() {
    let kit = Kit::new();
    let seen = Seen::<&'static str>::default();
    let engine = kit.engine(Owners(seen.clone()));
    let frames = engine.cx(Part::Widgets).frames;
    let drawn = |revision| WidgetFrame {
        root: Node::default(),
        revision,
    };
    let (mut clock, mut queue) = (engine.frame("clock"), engine.frame("queue"));
    assert_eq!(**clock.borrow(), WidgetFrame::default(), "empty, not missing");
    kit.rt.run_until_idle();
    assert!(read(&seen).is_empty(), "looking mounts nothing");

    // What changed since the last time, and what is there now.
    let mut look = || {
        let changed = (clock.has_changed().unwrap(), queue.has_changed().unwrap());
        let revisions = (clock.borrow_and_update().revision, queue.borrow_and_update().revision);
        (changed, revisions)
    };
    frames.set("clock", drawn(1));
    assert_eq!(look(), ((true, false), (1, 0)));
    frames.set("queue", drawn(4));
    frames.set("clock", drawn(1));
    assert_eq!(look(), ((false, true), (1, 4)), "the same revision is no news");
    let later = engine.frame("clock").borrow().revision;
    assert_eq!(later, 1, "it is there for whoever comes later");
    frames.remove("clock");
    assert_eq!(look(), ((true, false), (0, 4)));
    frames.set("clock", drawn(2));
    assert_eq!(look(), ((true, false), (2, 4)), "back for whoever still looks");
}

/// The same promise for notices and requests. `number` reads what `send` has sent.
fn handed_out_once<T: MaybeSend + 'static>(
    kit: &Kit,
    send: impl Fn(u32),
    next: impl Fn() -> BoxFut<'static, T>,
    number: fn(T) -> u32,
) {
    let ask = || at_once(next()).map(number);
    send(1);
    send(2);
    assert_eq!(
        [ask(), ask(), ask()],
        [Some(1), Some(2), None],
        "sent before the first screen"
    );

    let mut gone = next();
    let waits = gone.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    assert!(waits.is_pending());
    send(3);
    drop(gone);
    assert_eq!([ask(), ask()], [Some(3), None], "a screen that left took nothing along");

    let got = Seen::<(&'static str, u32)>::default();
    for screen in ["left", "right"] {
        let (thing, got) = (next(), got.clone());
        let task = async move { write(&got, (screen, number(thing.await))) };
        kit.rt.spawn(screen, Box::pin(task)).detach();
    }
    kit.rt.run_until_idle();
    send(4);
    send(5);
    kit.rt.run_until_idle();
    assert_eq!(read(&got), [("left", 4), ("right", 5)], "two ask at the same time");

    (1..=17).for_each(send);
    let left: Vec<u32> = std::iter::from_fn(ask).collect();
    assert_eq!(left, (2..=17).collect::<Vec<u32>>(), "sixteen wait, the oldest went");
}

#[test]
fn messages_are_handed_out_once() {
    let kit = Kit::new();
    let engine = kit.builder().build();
    let cx = engine.cx(Part::Home);
    handed_out_once(
        &kit,
        |n| cx.notice(notice(NoticeLevel::Info, &n.to_string())),
        || engine.next_notice(),
        |notice: Notice| notice.key.parse().unwrap(),
    );
    let command = |n: u32| UiRequest::Command {
        id: n.to_string(),
        grants: None,
    };
    handed_out_once(
        &kit,
        |n| cx.request(command(n)),
        || engine.next_request(),
        |request: UiRequest| match request {
            UiRequest::Command { id, .. } => id.parse().unwrap(),
            other => panic!("nobody sent {other:?}"),
        },
    );
}
