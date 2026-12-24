//! Listeners: how they start, what they hear, and how they end.

use std::future::{pending, ready};
use std::sync::{Arc, Mutex};

use au_contracts::engine::{EngineApi, Intent};
use au_contracts::error::CoreError;
use au_contracts::ids::SourceId;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};
use au_engine::spine::{EngineCx, Event, Modules, Part};

use crate::{Kit, Seen, at_once, read, remove_bookmark, starting, toggle, write};

#[test]
fn every_listener_starts_once() {
    let kit = Kit::new();
    let seen = Seen::<Part>::default();
    let written = seen.clone();
    let _engine = kit.engine(starting(move |cx| {
        write(&written, cx.part());
        None
    }));
    kit.rt.advance_ms(60_000);
    assert_eq!(read(&seen), Part::ALL);
}

#[test]
fn no_event_is_lost() {
    let kit = Kit::new();
    let seen = Seen::<(Part, Option<Event>)>::default();
    let written = seen.clone();
    let engine = kit.engine(starting(move |cx| {
        let own = cx.clone();
        let nap_ms = match cx.part() {
            // The first of all has news at once, when the others have not even begun to listen.
            Part::System => return Some(cx.spawn(async move { own.emit(Event::QueueEnded) })),
            Part::Library => 0,
            Part::Scrobble => 60_000,
            _ => return None,
        };
        let (written, mut events) = (written.clone(), cx.listen());
        Some(cx.spawn(async move {
            own.rt.sleep_ms(nap_ms).await;
            while let Some(event) = events.recv().await {
                write(&written, (own.part(), Some(event)));
            }
            write(&written, (own.part(), None));
        }))
    }));
    let heard = |part: Part| -> Vec<Option<Event>> {
        let (own, others): (Vec<_>, Vec<_>) = read(&seen).into_iter().partition(|(of, _)| *of == part);
        seen.lock().unwrap().extend(others);
        own.into_iter().map(|(_, event)| event).collect()
    };
    let scan = |source| Event::ScanFinished {
        source: SourceId(source),
    };
    kit.rt.run_until_idle();
    let player = engine.cx(Part::Playback);
    (1..=3).for_each(|source| player.emit(scan(source)));
    kit.rt.advance_ms(59_999);
    let all = [Some(Event::QueueEnded), Some(scan(1)), Some(scan(2)), Some(scan(3))];
    assert_eq!(heard(Part::Library), all);
    assert_eq!(heard(Part::Scrobble), []);
    kit.rt.advance_ms(1);
    assert_eq!(heard(Part::Scrobble), all, "after a minute of sleep");

    player.emit(scan(4));
    kit.rt.block_on(engine.shutdown());
    for part in [Part::Library, Part::Scrobble] {
        assert_eq!(
            heard(part),
            [Some(scan(4)), None],
            "also what comes last, and then the end"
        );
    }
}

/// Listeners that need this long to save their things. `None`: this one never comes to an end.
struct Saving {
    needs_ms: &'static [(Part, Option<u64>)],
    saved: Seen<(&'static str, u64)>,
}

impl Modules for Saving {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        let (_, needs_ms) = *self.needs_ms.iter().find(|(part, _)| *part == cx.part())?;
        let (own, saved) = (cx.clone(), self.saved.clone());
        Some(cx.spawn(async move {
            own.stopping().await;
            match needs_ms {
                Some(ms) => own.rt.sleep_ms(ms).await,
                None => pending().await,
            }
            write(&saved, (own.part().name(), own.rt.mono_ms()));
        }))
    }

    fn handle(&self, cx: EngineCx, _: Intent) -> BoxFut<'static, Result<(), CoreError>> {
        write(&self.saved, ("an intent", cx.rt.mono_ms()));
        Box::pin(ready(Ok(())))
    }
}

#[test]
fn shutdown_flushes() {
    let kit = Kit::new();
    let saved = Seen::<(&'static str, u64)>::default();
    let engine = kit.engine(Saving {
        needs_ms: &[
            (Part::Library, Some(100)),
            (Part::Playback, Some(200)),
            (Part::Home, Some(50)),
        ],
        saved: saved.clone(),
    });
    kit.rt.run_until_idle();
    engine.dispatch(remove_bookmark(1));
    kit.rt.block_on(engine.shutdown());
    let in_order = [("an intent", 0), ("home", 50), ("playback", 250), ("library", 350)];
    assert_eq!(
        read(&saved),
        in_order,
        "what the user did last, then the listener that started last"
    );
    assert!(kit.rt.tasks().is_empty());
    engine.dispatch(toggle());
    kit.rt.advance_ms(1000);
    assert_eq!(read(&saved), [], "it is over");

    let kit = Kit::new();
    let engine = kit.engine(Saving {
        needs_ms: &[
            (Part::Library, Some(100)),
            (Part::Connect, Some(1200)),
            (Part::Home, None),
        ],
        saved: saved.clone(),
    });
    kit.rt.run_until_idle();
    kit.rt.block_on(engine.shutdown());
    let others = [("library", 1100), ("connect", 1700)];
    assert_eq!(
        read(&saved),
        others,
        "one that hangs does not cost them what they have to write"
    );
    assert_eq!(
        (kit.rt.mono_ms(), kit.rt.tasks().len()),
        (2000, 0),
        "nobody waits longer than this"
    );
}

/// What a module might keep: the engine itself.
type Kept = Mutex<Option<EngineCx>>;

#[test]
fn dropping_ends_everything_at_once() {
    let kit = Kit::new();
    let saved = Seen::<(&'static str, u64)>::default();
    let engine = kit.engine(Saving {
        needs_ms: &[(Part::Library, Some(0))],
        saved: saved.clone(),
    });
    // A module lets go of a task that never ends, and keeps the engine in its state. Neither may keep it alive.
    let cx = engine.cx(Part::Downloads);
    let own = cx.clone();
    cx.spawn(async move {
        let own = own; // all of it: without this only the clock moves in here, and the rest stays with the test
        loop {
            own.rt.sleep_ms(1000).await;
        }
    })
    .detach();
    *cx.state::<Kept>().lock().unwrap() = Some(cx.clone());
    assert!(
        cx.state::<Kept>().lock().unwrap().is_some(),
        "it is the same state every time"
    );
    drop(cx);
    kit.rt.run_until_idle();
    assert!(kit.rt.tasks().contains(&"downloads") && kit.rt.tasks().contains(&"library"));

    // From inside a task, on the only thread there is.
    kit.rt.spawn("owner", Box::pin(async move { drop(engine) })).detach();
    kit.rt.run_until_idle();
    assert!(kit.rt.tasks().is_empty(), "{:?}", kit.rt.tasks());
    assert_eq!(
        (read(&saved), kit.rt.mono_ms()),
        (vec![], 0),
        "nobody waited, nobody saved"
    );
    assert_eq!(Arc::strong_count(&kit.audio), 1, "nothing holds itself alive");
}

/// Brings back the queue after this time, or never.
struct Restoring(Option<u64>);

impl Modules for Restoring {
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        if cx.part() != Part::Session {
            return None;
        }
        let (own, hold, needs_ms) = (cx.clone(), cx.hold(), self.0);
        Some(cx.spawn(async move {
            match needs_ms {
                Some(ms) => own.rt.sleep_ms(ms).await,
                None => pending().await,
            }
            own.slices.queue.update(|queue| queue.count = 7);
            drop(hold);
            own.stopping().await;
        }))
    }
}

#[test]
fn screens_wait_for_what_was_there() {
    for (needs_ms, ready_at, count) in [(Some(300), 300, 7), (None, 2000, 0)] {
        let kit = Kit::new();
        let engine = kit.engine(Restoring(needs_ms));
        kit.rt.block_on(engine.ready());
        assert_eq!(
            (kit.rt.mono_ms(), engine.slices().queue.borrow().count),
            (ready_at, count)
        );
    }
    let kit = Kit::new();
    let engine = kit.engine(starting(|_| None));
    assert!(at_once(engine.ready()).is_some(), "there is nothing to wait for");
}
