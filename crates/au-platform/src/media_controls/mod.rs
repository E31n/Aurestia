//! Media keys and the player of the system: SMTC on Windows, MPRIS on Linux, Now Playing on macOS.
//!
//! Follows the playback slice and hands the system's buttons back as intents.

mod follow;
mod native;
mod shell;
mod system;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::engine::{EngineApi, Intent, PlaybackIntent, QueueIntent, ShuffleMode};
use au_contracts::error::CoreError;
use au_contracts::ids::CoverId;
use au_contracts::rt::{BoxFut, Runtime, TaskHandle};

use self::follow::follow;
use self::native::SouvlakiSystem;
use self::shell::ShellSink;

pub use self::shell::ShellEvent;
pub use self::system::{PlaybackState, Song, System, SystemEvent, SystemHandler};

/// The raw handle of the window that owns the system player. Only Windows needs it: its `HWND`.
pub type RawHandle = raw_window_handle::RawWindowHandle;

/// The Windows fast-forward and rewind buttons do not say how far; they jump this far.
const SEEK_STEP_MS: i32 = 10_000;

/// Finds a file path or an address for a cover, as the system player can load it. `None`: there is no cover.
pub trait CoverPath: Send + Sync + 'static {
    fn cover_path(&self, id: CoverId) -> BoxFut<'_, Option<String>>;
}

/// Drives the system player and turns its buttons into intents. Dropping it ends the task and clears the system player.
pub struct MediaControls {
    task: Option<TaskHandle>,
    system: Arc<dyn System>,
    gate: Arc<Gate>,
    shell: Arc<ShellSink>,
}

impl MediaControls {
    /// Starts the system player for this window.
    ///
    /// `rt` runs the one task that follows the slices. `window` is used on Windows only, where it is required.
    pub fn start(
        engine: Arc<dyn EngineApi>,
        rt: Arc<dyn Runtime>,
        window: Option<RawHandle>,
        covers: impl CoverPath,
    ) -> Result<Self, CoreError> {
        let hwnd = native_window(window)?;
        let system: Arc<dyn System> = Arc::new(SouvlakiSystem::start(hwnd)?);
        Self::start_with_system(engine, rt, system, covers)
    }

    /// Like [`start`](Self::start), with the system player given by the caller. Tests use a fake one.
    pub fn start_with_system(
        engine: Arc<dyn EngineApi>,
        rt: Arc<dyn Runtime>,
        system: Arc<dyn System>,
        covers: impl CoverPath,
    ) -> Result<Self, CoreError> {
        let shell = Arc::new(ShellSink::default());
        let gate = Arc::new(Gate::default());

        let event_engine = Arc::clone(&engine);
        let event_system = Arc::downgrade(&system);
        let event_shell = Arc::clone(&shell);
        system.attach(Box::new(move |event| {
            let system = event_system.upgrade();
            handle_event(event_engine.as_ref(), system.as_deref(), &event_shell, event);
        }))?;

        let task_engine = Arc::clone(&engine);
        let task_system = Arc::clone(&system);
        let task_gate = Arc::clone(&gate);
        let task = rt.spawn(
            "media controls",
            Box::pin(async move { follow(task_engine, task_system, covers, task_gate).await }),
        );

        Ok(Self {
            task: Some(task),
            system,
            gate,
            shell,
        })
    }

    /// Where [`ShellEvent`]s go. `EngineApi` has no request or exit call, so the shell sets this; events that came
    /// before are handed over at once.
    pub fn on_shell_event(&self, handler: impl Fn(ShellEvent) + Send + Sync + 'static) {
        self.shell.set(Arc::new(handler));
    }
}

impl Drop for MediaControls {
    fn drop(&mut self) {
        {
            let mut state = self.gate.lock();
            *state = GateState::Closed;
            clear(self.system.as_ref());
        }
        drop(self.task.take());
    }
}

fn handle_event(engine: &dyn EngineApi, system: Option<&dyn System>, shell: &ShellSink, event: SystemEvent) {
    match event {
        SystemEvent::Play => engine.dispatch(Intent::Playback(PlaybackIntent::Play)),
        SystemEvent::Pause => engine.dispatch(Intent::Playback(PlaybackIntent::Pause)),
        SystemEvent::Toggle => engine.dispatch(Intent::Playback(PlaybackIntent::Toggle)),
        SystemEvent::Stop => engine.dispatch(Intent::Playback(PlaybackIntent::Stop)),
        SystemEvent::Next => engine.dispatch(Intent::Playback(PlaybackIntent::Next)),
        SystemEvent::Previous => engine.dispatch(Intent::Playback(PlaybackIntent::Previous)),
        SystemEvent::Seek { forward } => {
            let delta_ms = if forward { SEEK_STEP_MS } else { -SEEK_STEP_MS };
            engine.dispatch(Intent::Playback(PlaybackIntent::SeekBy { delta_ms }));
        }
        SystemEvent::SeekBy { delta_ms } => {
            if delta_ms != 0 {
                engine.dispatch(Intent::Playback(PlaybackIntent::SeekBy { delta_ms }));
            }
        }
        SystemEvent::SetPosition { ms } => {
            let play = engine.slices().playback.borrow().play;
            engine.dispatch(Intent::Playback(PlaybackIntent::SeekTo {
                ms,
                play,
                sequence: 0,
            }));
        }
        SystemEvent::SetVolume { value } => {
            if !value.is_finite() {
                return;
            }
            let value = value.clamp(0.0, 1.0);
            engine.dispatch(Intent::Playback(PlaybackIntent::SetVolume { value: value as f32 }));
            if let Some(system) = system && let Err(error) = system.set_volume(value) {
                tracing::warn!(%error, "the system player did not take the volume");
            }
        }
        SystemEvent::SetShuffle { on } => {
            let mode = if on { ShuffleMode::Tracks } else { ShuffleMode::Off };
            engine.dispatch(Intent::Queue(QueueIntent::SetShuffle { mode }));
        }
        SystemEvent::Raise => shell.emit(ShellEvent::Raise),
        SystemEvent::Quit => shell.emit(ShellEvent::Quit),
    }
}

#[cfg(target_os = "windows")]
fn native_window(window: Option<RawHandle>) -> Result<Option<usize>, CoreError> {
    use au_contracts::error::ErrorCode;

    match window {
        Some(raw_window_handle::RawWindowHandle::Win32(handle)) => Ok(Some(handle.hwnd.get() as usize)),
        Some(_) => Err(CoreError::new(
            ErrorCode::InvalidInput,
            "media controls need a Win32 window handle",
        )),
        None => Err(CoreError::new(
            ErrorCode::InvalidInput,
            "Windows media controls need a window handle",
        )),
    }
}

#[cfg(not(target_os = "windows"))]
fn native_window(_window: Option<RawHandle>) -> Result<Option<usize>, CoreError> {
    Ok(None)
}

/// Whether the task may still touch the system player.
#[derive(Clone, Copy, Default)]
enum GateState {
    #[default]
    Open,
    Closed,
}

/// Orders the task's updates against the final clear when [`MediaControls`] is dropped.
#[derive(Default)]
struct Gate {
    state: Mutex<GateState>,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, GateState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn clear(system: &dyn System) {
    if let Err(error) = system.set_song(None) {
        tracing::warn!(%error, "the system player did not clear the song");
    }
    if let Err(error) = system.set_playback(PlaybackState::Stopped) {
        tracing::warn!(%error, "the system player did not stop");
    }
}
