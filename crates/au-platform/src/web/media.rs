//! Page-side Media Session. The screen's EngineApi already knows how to reach the player.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::engine::{
    CoverData, EngineApi, Intent, PlayStatus, PlaybackIntent, PlaybackSlice, Query, QueryResult,
};
use au_contracts::error::CoreError;
use au_contracts::ids::CoverId;
use au_contracts::rt::{Runtime, TaskHandle};
use js_sys::{Array, Promise, Uint8Array};
use wasm_bindgen::prelude::*;

use super::{WebRuntime, browser_error};

// web-sys gates Media Session behind web_sys_unstable_apis. Browsers support different subsets
// of the actions. Failure to register one must not take down the remaining media buttons.
#[wasm_bindgen(inline_js = r#"
function silentLoop() {
    // A local 16-second mono PCM WAV. Some browsers require a playing media element for keys.
    const length = 16 * 8000;
    const bytes = new Uint8Array(44 + length);
    const view = new DataView(bytes.buffer);
    const text = (offset, value) => bytes.set(new TextEncoder().encode(value), offset);
    text(0, "RIFF");
    view.setUint32(4, 36 + length, true);
    text(8, "WAVEfmt ");
    view.setUint32(16, 16, true);
    view.setUint16(20, 1, true);
    view.setUint16(22, 1, true);
    view.setUint32(24, 8000, true);
    view.setUint32(28, 8000, true);
    view.setUint16(32, 1, true);
    view.setUint16(34, 8, true);
    text(36, "data");
    view.setUint32(40, length, true);
    bytes.fill(128, 44);
    const audio = new Audio(URL.createObjectURL(new Blob([bytes], {type:"audio/wav"})));
    audio.loop = true;
    return audio;
}
export function attach(send) {
    const session = navigator.mediaSession;
    if (!session || !globalThis.MediaMetadata) throw new DOMException("", "NotSupportedError");
    const actions = [];
    let live = true, audio, cover, song, state;
    for (const name of ["play","pause","stop","nexttrack","previoustrack","seekto","seekforward","seekbackward"]) {
        try {
            session.setActionHandler(name, details => {
                if (live) send(name, name === "seekto" ? details?.seekTime : details?.seekOffset ?? 10);
            });
            actions.push(name);
        } catch {}
    }
    if (!actions.includes("play") || !actions.includes("pause")) {
        for (const name of actions) session.setActionHandler(name, null);
        throw new DOMException("", "NotSupportedError");
    }
    function metadata() {
        session.metadata = song ? new MediaMetadata({...song, artwork:cover ? [{src:cover}] : []}) : null;
    }
    function clearCover() {
        if (cover) URL.revokeObjectURL(cover);
        cover = undefined;
    }
    return {
        show(fields, next, duration, position, speed, resetCover) {
            if (!live) return;
            const [title,artist,album] = fields;
            if (resetCover) clearCover();
            if (!state || resetCover || title !== song?.title || artist !== song?.artist || album !== song?.album) {
                song = fields.length ? {title,artist,album} : undefined;
                metadata();
            }
            if (state !== next && audio) {
                if (next === "playing") audio.play().catch(() => {});
                else audio.pause();
            }
            state = next;
            session.playbackState = next;
            if (session.setPositionState) {
                if (duration > 0) session.setPositionState({duration,position,playbackRate:speed});
                else session.setPositionState();
            }
        },
        artwork(bytes) {
            if (!live || !song) return;
            clearCover();
            cover = URL.createObjectURL(new Blob([bytes]));
            metadata();
        },
        async activate() {
            audio ??= silentLoop();
            await audio.play();
            if (!live || state !== "playing") audio.pause();
        },
        dispose() {
            live = false;
            for (const name of actions) {
                try { session.setActionHandler(name, null); } catch {}
            }
            if (audio) {
                audio.pause();
                URL.revokeObjectURL(audio.src);
            }
            clearCover();
            session.metadata = null;
            session.playbackState = "none";
            session.setPositionState?.();
        }
    };
}
"#)]
extern "C" {
    #[derive(Clone)]
    type Session;
    #[wasm_bindgen(catch)]
    fn attach(send: &JsValue) -> Result<Session, JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn show(
        this: &Session,
        fields: &Array,
        state: &str,
        duration: f64,
        position: f64,
        speed: f64,
        reset: bool,
    ) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural, catch)]
    fn artwork(this: &Session, bytes: Uint8Array) -> Result<(), JsValue>;
    #[wasm_bindgen(method, structural)]
    fn activate(this: &Session) -> Promise;
    #[wasm_bindgen(method, structural, catch)]
    fn dispose(this: &Session) -> Result<(), JsValue>;
}

fn action(name: &str, seconds: f64, play: u64) -> Option<PlaybackIntent> {
    let ms = seconds * 1000.0;
    let valid = ms.is_finite() && ms >= 0.0;
    Some(match name {
        "play" => PlaybackIntent::Play,
        "pause" => PlaybackIntent::Pause,
        "stop" => PlaybackIntent::Stop,
        "nexttrack" => PlaybackIntent::Next,
        "previoustrack" => PlaybackIntent::Previous,
        "seekto" if valid => PlaybackIntent::SeekTo {
            ms: ms.round() as u32,
            play,
            sequence: 0,
        },
        "seekforward" if valid => PlaybackIntent::SeekBy {
            delta_ms: ms.round() as i32,
        },
        "seekbackward" if valid => PlaybackIntent::SeekBy {
            delta_ms: -(ms.round() as i32),
        },
        _ => return None,
    })
}

struct Display {
    session: Session,
    play: Rc<Cell<u64>>,
    cover: Option<CoverId>,
    _loading: Option<TaskHandle>,
}

impl Display {
    fn update(&mut self, engine: &dyn EngineApi, slice: &PlaybackSlice) -> Result<(), CoreError> {
        let track = slice
            .track
            .as_ref()
            .filter(|_| !matches!(slice.status, PlayStatus::Idle | PlayStatus::Failed));
        let cover = track.and_then(|song| song.cover);
        let changed = self.cover != cover;
        let (fields, state, duration) = if let Some(song) = track {
            let artist = song
                .artists
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let album = song.album.as_ref().map_or("", |album| album.title.as_str());
            let fields = Array::of3(&song.title.as_str().into(), &artist.into(), &album.into());
            let state = match slice.status {
                PlayStatus::Loading | PlayStatus::Buffering | PlayStatus::Playing => "playing",
                _ => "paused",
            };
            let duration = if slice.duration_ms == 0 {
                song.duration_ms
            } else {
                slice.duration_ms
            };
            (fields, state, duration)
        } else {
            (Array::new(), "none", 0)
        };
        let position = slice.position_at(engine.mono_ms()).min(duration);
        self.session
            .show(
                &fields,
                state,
                f64::from(duration) / 1000.0,
                f64::from(position) / 1000.0,
                f64::from(slice.dsp.speed),
                changed,
            )
            .map_err(browser_error)?;
        self.play.set(slice.play);
        if changed {
            self.cover = cover;
            // Cancelling a previous cover query keeps late artwork off the next song.
            self._loading = cover.map(|id| {
                let session = self.session.clone();
                let answer = engine.query(Query::Cover { id, px: 512 });
                WebRuntime.spawn(
                    "media cover",
                    Box::pin(async move {
                        if let Ok(QueryResult::Cover(CoverData::Bytes(bytes))) = answer.await {
                            let _ = session.artwork(Uint8Array::from(bytes.as_slice()));
                        }
                    }),
                )
            });
        }
        Ok(())
    }
}

/// Keep alive on the page. Dropping unregisters every handler and clears the system player.
pub struct WebMediaSession {
    session: Session,
    _button: Closure<dyn FnMut(String, f64)>,
    _updates: TaskHandle,
}

impl WebMediaSession {
    pub fn new(engine: Arc<dyn EngineApi>) -> Result<Self, CoreError> {
        let mut playback = engine.slices().playback.clone();
        let play = Rc::new(Cell::new(0));
        let shown = play.clone();
        let target = engine.clone();
        let button = Closure::<dyn FnMut(String, f64)>::own_assert_unwind_safe(move |name: String, seconds: f64| {
            if let Some(intent) = action(&name, seconds, shown.get()) {
                target.dispatch(Intent::Playback(intent));
            }
        });
        let session = attach(button.as_ref()).map_err(browser_error)?;
        let mut display = Display {
            session: session.clone(),
            play,
            cover: None,
            _loading: None,
        };
        let initial = playback.borrow_and_update().clone();
        if let Err(error) = display.update(engine.as_ref(), &initial) {
            let _ = session.dispose();
            return Err(error);
        }
        let updates = WebRuntime.spawn(
            "media session",
            Box::pin(async move {
                while playback.changed().await.is_ok() {
                    let slice = playback.borrow_and_update().clone();
                    if let Err(error) = display.update(engine.as_ref(), &slice) {
                        tracing::warn!(%error, "browser media controls did not take the playback state");
                    }
                }
            }),
        );
        Ok(Self {
            session,
            _button: button,
            _updates: updates,
        })
    }

    /// Call from a play gesture on browsers that only grant media keys to a playing HTML element.
    /// The app's audio still flows directly from its audio worker to the worklet.
    pub async fn activate_element(&self) -> Result<(), CoreError> {
        self.session.activate().await.map_err(browser_error)?;
        Ok(())
    }
}

impl Drop for WebMediaSession {
    fn drop(&mut self) {
        let _ = self.session.dispose();
    }
}
