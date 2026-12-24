//! Intents in, slices out: what every later feature relies on. One thread, and a clock that only jumps.
//!
//! The modules in here are made up, so these tests stay true while the real ones are being filled in.
#![cfg(test)]

mod failures;
mod intents;
mod listeners;
mod modules;
// In the browser a panic ends the whole program. Nothing is left there that could contain it.
#[cfg(not(target_family = "wasm"))]
mod panics;
mod slices;

use std::future::Future;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use au_contracts::engine::{Intent, LibraryIntent, PlaybackIntent};
use au_contracts::error::CoreError;
use au_contracts::ids::BookmarkId;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, TaskHandle};
use au_engine::spine::{EngineCx, Modules};
use au_engine::{Engine, EngineBuilder, Hooks, ProviderFactories};
use au_testkit::{FakeAudio, FakeFiles, FakePlatform, FakeRuntime};

/// What an engine needs around it.
struct Kit {
    rt: Arc<FakeRuntime>,
    platform: Arc<FakePlatform>,
    audio: Arc<FakeAudio>,
}

impl Kit {
    fn new() -> Self {
        let rt = FakeRuntime::new();
        Self {
            platform: FakePlatform::new(),
            audio: FakeAudio::new(rt.clone()),
            rt,
        }
    }

    fn builder(&self) -> EngineBuilder {
        EngineBuilder {
            rt: self.rt.clone(),
            platform: self.platform.clone(),
            files: FakeFiles::new(),
            db: None,
            net: None,
            audio: self.audio.clone(),
            factories: ProviderFactories::new(),
            hooks: Hooks::default(),
        }
    }

    fn engine(&self, modules: impl Modules) -> Engine {
        self.builder().build_with(modules)
    }
}

/// Has one function in the place of every `handle`.
struct Handling<F>(F);

impl<F, W> Modules for Handling<F>
where
    F: Fn(EngineCx, Intent) -> W + MaybeSend + MaybeSync + 'static,
    W: Future<Output = Result<(), CoreError>> + MaybeSend + 'static,
{
    fn handle(&self, cx: EngineCx, intent: Intent) -> BoxFut<'static, Result<(), CoreError>> {
        Box::pin((self.0)(cx, intent))
    }
}

fn handling<F, W>(handle: F) -> Handling<F>
where
    F: Fn(EngineCx, Intent) -> W,
    W: Future<Output = Result<(), CoreError>>,
{
    Handling(handle)
}

/// Has one function in the place of every `start`.
struct Starting<F>(F);

impl<F> Modules for Starting<F>
where
    F: Fn(&EngineCx) -> Option<TaskHandle> + MaybeSend + MaybeSync + 'static,
{
    fn start(&self, cx: &EngineCx) -> Option<TaskHandle> {
        (self.0)(cx)
    }
}

fn starting<F>(start: F) -> Starting<F>
where
    F: Fn(&EngineCx) -> Option<TaskHandle>,
{
    Starting(start)
}

/// What the made-up modules have written down.
type Seen<T> = Arc<Mutex<Vec<T>>>;

fn write<T>(seen: &Seen<T>, thing: T) {
    seen.lock().unwrap().push(thing);
}

/// What was written since the last time.
fn read<T>(seen: &Seen<T>) -> Vec<T> {
    std::mem::take(&mut *seen.lock().unwrap())
}

/// `None` when it would have to wait.
fn at_once<T>(mut future: BoxFut<'static, T>) -> Option<T> {
    match future.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Some(value),
        Poll::Pending => None,
    }
}

/// Whether the user can read it. The keys of a module begin with the name of its folder.
fn has_text(key: &str) -> bool {
    let texts = include_str!("../../src/spine/notices.en.ftl");
    let Some(name) = key.strip_prefix("spine.") else {
        return false;
    };
    texts.lines().any(|line| line.starts_with(&format!("{name} = ")))
}

/// For `playback`.
fn toggle() -> Intent {
    Intent::Playback(PlaybackIntent::Toggle)
}

/// For `practice`, in the same domain.
fn no_loop() -> Intent {
    Intent::Playback(PlaybackIntent::SetLoop { range: None })
}

/// For `library`.
fn remove_bookmark(id: i64) -> Intent {
    Intent::Library(LibraryIntent::RemoveBookmark { id: BookmarkId(id) })
}
