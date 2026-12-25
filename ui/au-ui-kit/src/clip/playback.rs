//! One background job per frame. No locks or waits on the paint path.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;

use au_contracts::home::ArtProblem::{self, NotFound, TooLarge};
use gpui_kit::{AsyncApp, RenderImage};

use super::budget::Budget;
use super::decode::Decoder;
use super::{Bytes, Options, Source};

const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(super) struct Playback {
    pub frames: VecDeque<Arc<RenderImage>>,
    pub problem: Option<ArtProblem>,
    pub length: u64,
    pub ended: bool,
    pub busy: bool,
    elapsed: u64,
    decoder: Option<Decoder>,
    bytes: Option<Bytes>,
}

pub(super) fn delay_ns(frame: &RenderImage) -> u64 {
    let (n, d) = frame.delay(0).numer_denom_ms();
    (u64::from(n) * 1_000_000).div_ceil(u64::from(d))
}

impl Playback {
    pub fn wants_frame(&self, capacity: usize) -> bool {
        !self.busy && !self.ended && self.problem.is_none() && self.frames.len() < capacity
    }
}

pub(super) async fn fill(
    state: Rc<RefCell<Playback>>,
    source: Source,
    options: Options,
    budget: Budget,
    cx: &AsyncApp,
) {
    let result = decode(&state, source, options, &budget, cx).await;
    let mut player = state.borrow_mut();
    player.busy = false;
    if let Err(problem) = result {
        player.problem = Some(problem);
        player.decoder = None;
        drop(player);
        cx.refresh();
    }
}

async fn decode(
    state: &RefCell<Playback>,
    source: Source,
    options: Options,
    budget: &Budget,
    cx: &AsyncApp,
) -> Result<(), ArtProblem> {
    let cached = state.borrow().bytes.clone();
    let bytes = match cached {
        Some(bytes) => bytes,
        None => {
            let bytes = match source {
                Source::Path(path) => load(path, cx).await?,
                Source::Bytes(bytes) => bytes,
            };
            if bytes.len() > MAX_BYTES {
                return Err(TooLarge);
            }
            state.borrow_mut().bytes = Some(bytes.clone());
            bytes
        }
    };
    let executor = cx.background_executor();
    while state.borrow().frames.len() < options.capacity(budget) {
        let saved = state.borrow_mut().decoder.take();
        let mut decoder = match saved {
            Some(decoder) => decoder,
            None => {
                let input = bytes.clone();
                executor.spawn(async move { Decoder::new(input) }).await?
            }
        };
        let canvas = decoder.canvas_bytes();
        if canvas != 0 {
            let Some(permit) = budget.reserve(canvas, cx) else {
                state.borrow_mut().decoder = Some(decoder);
                break;
            };
            decoder.canvas = Some(permit);
        }
        let Some(permit) = budget.reserve(options.frame_bytes(), cx) else {
            state.borrow_mut().decoder = Some(decoder);
            break;
        };
        let (decoder, result, permit) = executor
            .spawn(async move {
                let result = decoder.next(options.size);
                (decoder, result, permit)
            })
            .await;
        let mut player = state.borrow_mut();
        let Some(image) = result? else {
            player.length = player.elapsed;
            player.elapsed = 0;
            if !options.looping {
                player.ended = true;
                break;
            }
            continue;
        };
        budget.track(&image, permit);
        player.elapsed += delay_ns(&image);
        let first = player.frames.is_empty();
        player.frames.push_back(image);
        if options.still {
            player.ended = true;
        } else {
            player.decoder = Some(decoder);
        }
        drop(player);
        if first {
            cx.refresh();
        }
        if options.still {
            break;
        }
    }
    Ok(())
}

#[cfg(not(target_family = "wasm"))]
async fn load(path: String, cx: &AsyncApp) -> Result<Bytes, ArtProblem> {
    use std::io::Read as _;

    cx.background_executor()
        .spawn(async move {
            let file = std::fs::File::open(path).map_err(|_| NotFound)?;
            let mut data = Vec::new();
            file.take(MAX_BYTES as u64 + 1)
                .read_to_end(&mut data)
                .map_err(|_| NotFound)?;
            Ok(data.into())
        })
        .await
}

#[cfg(target_family = "wasm")]
async fn load(path: String, cx: &AsyncApp) -> Result<Bytes, ArtProblem> {
    use au_contracts::engine::{Query, QueryResult};

    let engine = cx
        .update(|cx| crate::UiCx::shared(cx).map(|ui| ui.engine.clone()))
        .ok_or(NotFound)?;
    match engine.query(Query::Blob { path }).await {
        Ok(QueryResult::Bytes(bytes)) => cx.background_executor().spawn(async move { Ok(bytes.into()) }).await,
        _ => Err(NotFound),
    }
}
