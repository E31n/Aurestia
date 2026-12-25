//! The decoder never owns the pipeline lock. Only complete, playable clips
//! wake control, including when there is no device yet to ask for samples.

mod load;
mod mixer;

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use au_contracts::rt::{Runtime, TaskHandle};
use tokio::sync::mpsc;

use crate::bytes::ByteOpener;
use crate::output::{Ask, Place, Render};
pub(crate) use mixer::Mixer;

// Ask::ahead is an ear clock. Only the frames still in the ring can be
// replaced. Scope this extra count to one synchronous producer call so that
// other sinks (including the browser) can keep the same Render interface.
thread_local! {
    static QUEUED: Cell<Option<usize>> = const { Cell::new(None) };
}

/// What still waits in front of the device while a block is made. `None`: this sink does not say.
pub(crate) fn queued() -> Option<usize> {
    QUEUED.get()
}

pub(crate) fn render_queued(render: &mut Render, queued: usize, ask: Ask<'_>) -> Place {
    let previous = QUEUED.replace(Some(queued));
    let place = render(ask);
    QUEUED.set(previous);
    place
}

struct Clip {
    path: String,
    rate: u32,
    frames: Vec<[f32; 2]>,
}

pub(crate) struct Sound {
    clip: Arc<Clip>,
    volume: f32,
}

pub struct ShortSounds {
    requests: mpsc::Sender<(String, f32)>,
    ready: mpsc::Receiver<Sound>,
    busy: Arc<AtomicBool>,
    _task: TaskHandle,
}

impl ShortSounds {
    pub fn new(rt: Arc<dyn Runtime>, open: Arc<dyn ByteOpener>) -> Self {
        let (requests, receive) = mpsc::channel(32);
        let (send, ready) = mpsc::channel(8);
        let task = rt.spawn("au-audio-short", Box::pin(load::run(open, receive, send)));
        Self {
            requests,
            ready,
            busy: Arc::default(),
            _task: task,
        }
    }

    pub(crate) fn mixer(&self) -> Mixer {
        Mixer::new(self.busy.clone())
    }

    pub fn play(&self, path: String, volume: f32) {
        if volume.is_finite() && volume > 0.0 {
            let _ = self.requests.try_send((path, volume.min(1.0)));
        }
    }

    pub(crate) async fn ready(&mut self) -> Option<Sound> {
        self.ready.recv().await
    }

    pub fn busy(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }
}
