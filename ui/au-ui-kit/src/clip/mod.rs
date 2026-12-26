//! Moving pictures. Opening is lazy. Call start with the app when the clip becomes visible,
//! then sample frame with monotonic milliseconds. Keep drawing fallback art until ready.
//! Stop when hidden. The first successful sample starts the playback clock.

mod budget;
mod decode;
mod page;
mod playback;

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use au_contracts::home::ArtProblem;
use gpui_kit::{App, AsyncApp, RenderImage, Task};
use image::{Frame, RgbaImage};

use budget::Budget;
pub use budget::decoded_bytes;
pub use page::atlas_page;
use playback::{Playback, delay_ns};

use crate::Registry;

pub fn register(_: &mut Registry) {}

/// Probe a local clip off the UI thread using the player's decoder. A single
/// still frame is not an animation, even if the container supports motion.
#[cfg(not(target_family = "wasm"))]
pub fn check_animation(bytes: Vec<u8>) -> Result<(), ArtProblem> {
    let mut decoder = decode::Decoder::new(bytes.into())?;
    for _ in 0..2 {
        decoder.next((1, 1))?.ok_or(ArtProblem::NotAnImage)?;
    }
    Ok(())
}

#[cfg(all(test, not(target_family = "wasm")))]
#[test]
fn animation_probe_requires_two_decodable_frames() {
    fn sample(count: usize) -> Vec<u8> {
        let mut bytes = Vec::new();
        {
            let mut encoder = gif::Encoder::new(&mut bytes, 1, 1, &[0, 0, 0, 255, 255, 255]).expect("header");
            for index in 0..count {
                let frame = gif::Frame::from_indexed_pixels(1, 1, vec![index as u8], None);
                encoder.write_frame(&frame).expect("pixel");
            }
        }
        bytes
    }
    assert_eq!(check_animation(sample(1)), Err(ArtProblem::NotAnImage));
    assert_eq!(check_animation(sample(2)), Ok(()));
    assert_eq!(check_animation(Vec::new()), Err(ArtProblem::NotAnImage));
}

type Size = (u32, u32);
type Bytes = Arc<[u8]>;

#[derive(Clone)]
enum Source {
    Path(String),
    Bytes(Bytes),
}

#[derive(Clone, Copy)]
struct Options {
    size: Size,
    still: bool,
    looping: bool,
}

impl Options {
    fn frame_bytes(self) -> usize {
        (self.size.0 * self.size.1 * 4) as usize
    }

    fn capacity(self, budget: &Budget) -> usize {
        // Leave room for other pictures even when one starts first.
        if self.still {
            1
        } else {
            (8 * 1024 * 1024 / self.frame_bytes()).clamp(2, budget.capacity())
        }
    }
}

fn target((w, h): Size) -> Size {
    let scale = w.max(h).max(2048) as u64;
    let side = |n| (u64::from(n) * 2048 / scale).max(1) as u32;
    (side(w), side(h))
}

pub struct Clip {
    source: Source,
    options: Options,
    app: Option<(AsyncApp, Budget)>,
    task: Option<Task<()>>,
    state: Rc<RefCell<Playback>>,
    until: Option<u64>,
    finished: bool,
}

impl Clip {
    /// A cached file on desktop, a Query::Blob key in the browser. Size is in device pixels.
    pub fn open(path: impl Into<String>, size: Size) -> Self {
        Self::new(Source::Path(path.into()), size)
    }

    pub fn from_bytes(bytes: Vec<u8>, size: Size) -> Self {
        Self::new(Source::Bytes(bytes.into()), size)
    }

    fn new(source: Source, size: Size) -> Self {
        Self {
            source,
            options: Options {
                size: target(size),
                still: false,
                looping: true,
            },
            app: None,
            task: None,
            state: Rc::default(),
            until: None,
            finished: false,
        }
    }

    /// Attach to the app's shared memory budget and start loading. Safe to repeat.
    pub fn start(&mut self, cx: &mut App) {
        if self.app.is_none() {
            let budget = cx.default_global::<Budget>().clone();
            budget.resize(0, self.options.frame_bytes());
            self.app = Some((cx.to_async(), budget));
        }
        self.fill();
    }

    fn fill(&mut self) {
        let Some((cx, budget)) = &self.app else { return };
        if !self.state.borrow().wants_frame(self.options.capacity(budget)) {
            return;
        }
        self.state.borrow_mut().busy = true;
        let state = self.state.clone();
        let source = self.source.clone();
        let options = self.options;
        let budget = budget.clone();
        self.task = Some(cx.spawn(async move |cx| playback::fill(state, source, options, budget, cx).await));
    }

    /// Cancel work and return the current texture, including when the view is removed.
    pub fn stop(&mut self) {
        self.reset();
        if let Some((_, budget)) = self.app.take() {
            budget.resize(self.options.frame_bytes(), 0);
        }
    }

    fn reset(&mut self) {
        self.task = None;
        if self.until.is_some()
            && let Some(image) = self.state.borrow_mut().frames.pop_front()
        {
            self.retire(image);
        }
        self.state = Rc::default();
        self.until = None;
        self.finished = false;
    }

    fn retire(&self, image: Arc<RenderImage>) {
        if let Some((cx, budget)) = &self.app {
            budget.retire(image, cx);
        }
    }

    pub fn resize(&mut self, size: Size) {
        let size = target(size);
        if size != self.options.size {
            let old = self.options.frame_bytes();
            self.options.size = size;
            if let Some((_, budget)) = &self.app {
                budget.resize(old, self.options.frame_bytes());
            }
            self.reset();
            self.fill();
        }
    }

    /// Set before start for reduced motion. Only the first frame will be decoded.
    pub fn set_still(&mut self, still: bool) {
        if self.options.still != still {
            self.options.still = still;
            self.reset();
            self.fill();
        }
    }

    /// Disable looping before starting a one-shot reaction.
    pub fn set_looping(&mut self, looping: bool) {
        if self.options.looping != looping {
            self.options.looping = looping;
            self.reset();
            self.fill();
        }
    }

    pub fn ready(&self) -> bool {
        let player = self.state.borrow();
        player.problem.is_none() && !player.frames.is_empty()
    }

    pub fn problem(&self) -> Option<ArtProblem> {
        self.state.borrow().problem
    }

    /// One complete pass, or zero while its final delay is still unknown.
    pub fn length_ms(&self) -> u64 {
        self.state.borrow().length.div_ceil(1_000_000)
    }

    /// A non-looping clip has shown its last frame for the full delay.
    pub fn finished(&self) -> bool {
        self.finished
    }

    /// Never waits for the decoder. A late frame leaves its predecessor visible.
    /// When loading the first frame, returns a shared transparent pixel.
    pub fn frame(&mut self, now: u64) -> Arc<RenderImage> {
        static EMPTY: LazyLock<Arc<RenderImage>> =
            LazyLock::new(|| Arc::new(RenderImage::new([Frame::new(RgbaImage::new(1, 1))])));
        let now = now.saturating_mul(1_000_000);
        let mut player = self.state.borrow_mut();
        if let Some(image) = player.frames.front() {
            let mut until = *self.until.get_or_insert_with(|| now.saturating_add(delay_ns(image)));
            while !self.options.still && now >= until {
                if player.frames.len() == 1 {
                    self.finished = player.ended;
                    break;
                }
                if let Some(old) = player.frames.pop_front() {
                    self.retire(old);
                }
                if let Some(next) = player.frames.front() {
                    until = until.saturating_add(delay_ns(next));
                }
            }
            self.until = Some(until);
        }
        let image = player.frames.front().cloned().unwrap_or_else(|| EMPTY.clone());
        drop(player);
        self.fill();
        image
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        self.stop();
    }
}
