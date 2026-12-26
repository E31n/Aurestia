use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use au_contracts::engine::{EngineApi, Query, Slices};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, Runtime, TaskHandle};
use tokio::sync::watch;

use crate::ack::AckFlow;
use crate::outbox::Outbox;
use crate::protocol::{self, Down, SliceKind, Up};
use crate::{Link, lock};

/// Numbers reserved per block from the engine's one counter. Several windows each get their own block, so all their
/// numbers stay unique and rising without asking the engine for every seek.
const SEEK_BLOCK: usize = 1024;

/// The engine's end of a bridge. Keeps the engine it wraps and the tasks that watch it.
pub struct EngineSide {
    engine: Arc<dyn EngineApi>,
    rt: Arc<dyn Runtime>,
    outbox: Arc<Outbox>,
    /// They end with this side.
    _tasks: Vec<TaskHandle>,
    slice_acks: [Arc<AckFlow>; SliceKind::COUNT],
    frames: Mutex<BTreeMap<String, WatchedFrame>>,
    queries: Arc<Mutex<BTreeMap<u64, QueryEntry>>>,
}

/// Dropping it ends its task, and with it the interest in the tile.
struct WatchedFrame {
    ack: Arc<AckFlow>,
    _task: TaskHandle,
}

struct QueryEntry {
    handle: TaskHandle,
    done: Arc<AtomicBool>,
}

impl QueryEntry {
    /// Drops the task handle, which stops the query's future on the engine.
    fn stop(self) {
        let Self { handle, .. } = self;
        drop(handle);
    }
}

impl EngineSide {
    pub fn new(engine: Arc<dyn EngineApi>, link: Arc<dyn Link>, rt: Arc<dyn Runtime>) -> Self {
        let outbox = Outbox::new(link);
        let seek = take_seek_block(engine.as_ref());
        protocol::send(
            &outbox,
            &Down::Welcome {
                mono_ms: engine.mono_ms(),
                seek,
            },
            "welcome",
        );

        let slices = engine.slices().clone();
        let slice_acks: [Arc<AckFlow>; SliceKind::COUNT] = std::array::from_fn(|_| AckFlow::new());
        let mut tasks = Vec::new();

        let Slices {
            playback,
            queue,
            library,
            sources,
            lyrics,
            theme,
            home,
            widgets,
            downloads,
            settings,
            connect,
            sound,
            system,
        } = slices;

        macro_rules! spawn_slice {
            ($receiver:ident, $kind:ident, $variant:ident) => {{
                let task_ack = slice_acks[SliceKind::$kind.index()].clone();
                let task_outbox = outbox.clone();
                let task_label = SliceKind::$kind.label();
                let task: BoxFut<'static, ()> = Box::pin(forward(
                    $receiver,
                    task_ack,
                    task_outbox,
                    task_label,
                    |seq, value| Down::$variant { seq, value },
                ));
                tasks.push(rt.spawn("au-bridge-slice", task));
            }};
        }

        spawn_slice!(playback, Playback, Playback);
        spawn_slice!(queue, Queue, Queue);
        spawn_slice!(library, Library, Library);
        spawn_slice!(sources, Sources, Sources);
        spawn_slice!(lyrics, Lyrics, Lyrics);
        spawn_slice!(theme, Theme, Theme);
        spawn_slice!(home, Home, Home);
        spawn_slice!(widgets, Widgets, Widgets);
        spawn_slice!(downloads, Downloads, Downloads);
        spawn_slice!(settings, Settings, Settings);
        spawn_slice!(connect, Connect, Connect);
        spawn_slice!(sound, Sound, Sound);
        spawn_slice!(system, System, System);

        {
            let engine = engine.clone();
            let outbox = outbox.clone();
            let task: BoxFut<'static, ()> = Box::pin(async move {
                loop {
                    let notice = engine.next_notice().await;
                    protocol::send(&outbox, &Down::Notice(notice), "notice");
                }
            });
            tasks.push(rt.spawn("au-bridge-notices", task));
        }
        {
            let engine = engine.clone();
            let outbox = outbox.clone();
            let task: BoxFut<'static, ()> = Box::pin(async move {
                loop {
                    let request = engine.next_request().await;
                    protocol::send(&outbox, &Down::Request(request), "request");
                }
            });
            tasks.push(rt.spawn("au-bridge-requests", task));
        }

        Self {
            engine,
            rt,
            outbox,
            _tasks: tasks,
            slice_acks,
            frames: Mutex::new(BTreeMap::new()),
            queries: Arc::new(Mutex::new(BTreeMap::new())),
        }
    }

    /// Handles one message from a screen. Malformed messages are logged and dropped.
    pub fn receive(&self, message: &[u8]) {
        // A decoder error can quote the contents of the message.
        let Ok(decoded) = protocol::decode::<Up>(message) else {
            tracing::error!(bytes = message.len(), "refusing a message that cannot be read");
            return;
        };

        match decoded {
            Up::Intent(intent) => self.engine.dispatch(intent),
            Up::Query { id, query } => self.start_query(id, query),
            Up::Cancel { id } => self.cancel_query(id),
            Up::SliceAck { slice, seq } => self.slice_acks[slice.index()].ack(seq),
            Up::FrameAck { instance, seq } => self.ack_frame(&instance, seq),
            Up::WatchFrame { instance } => self.watch_frame(instance),
            Up::LeaveFrame { instance } => {
                let left = lock(&self.frames).remove(&instance);
                drop(left);
            }
            Up::MoreSeek => {
                let numbers = take_seek_block(self.engine.as_ref());
                protocol::send(&self.outbox, &Down::Seek { numbers }, "seek");
            }
        }
    }

    fn start_query(&self, id: u64, query: Query) {
        let query_future = self.engine.query(query);
        let done = Arc::new(AtomicBool::new(false));
        let task_done = done.clone();
        let outbox = self.outbox.clone();
        let task: BoxFut<'static, ()> = Box::pin(async move {
            let result = query_future.await;
            if !protocol::send(&outbox, &Down::Answer { id, result }, "answer") {
                let result = Err(CoreError::new(ErrorCode::Internal, "cannot encode the query result"));
                protocol::send(&outbox, &Down::Answer { id, result }, "answer");
            }
            task_done.store(true, Ordering::Release);
        });
        let handle = self.rt.spawn("au-bridge-query", task);

        let (stale, replaced) = {
            let mut queries = lock(&self.queries);
            let finished: Vec<u64> = queries
                .iter()
                .filter(|(_, entry)| entry.done.load(Ordering::Acquire))
                .map(|(id, _)| *id)
                .collect();
            let mut old = Vec::with_capacity(finished.len());
            for finished in finished {
                if let Some(entry) = queries.remove(&finished) {
                    old.push(entry);
                }
            }
            let replaced = queries.insert(id, QueryEntry { handle, done });
            (old, replaced)
        };
        for entry in stale {
            entry.stop();
        }
        if let Some(entry) = replaced {
            entry.stop();
        }
    }

    fn cancel_query(&self, id: u64) {
        let removed = {
            let mut queries = lock(&self.queries);
            queries.remove(&id)
        };
        if let Some(entry) = removed {
            entry.stop();
        } else {
            tracing::trace!(id = id, "cancel for a query that is not running");
        }
    }

    fn ack_frame(&self, instance: &str, seq: u64) {
        let ack = {
            let frames = lock(&self.frames);
            frames.get(instance).map(|frame| frame.ack.clone())
        };
        if let Some(ack) = ack {
            ack.ack(seq);
        }
    }

    fn watch_frame(&self, instance: String) {
        if lock(&self.frames).contains_key(&instance) {
            return;
        }
        let ack = AckFlow::new();
        let receiver = self.engine.frame(&instance);
        let name = instance.clone();
        let build = move |seq, frame| Down::Frame {
            instance: name.clone(),
            seq,
            frame,
        };
        let task: BoxFut<'static, ()> = Box::pin(forward(receiver, ack.clone(), self.outbox.clone(), "frame", build));
        let _task = self.rt.spawn("au-bridge-frame", task);
        let twice = lock(&self.frames).insert(instance, WatchedFrame { ack, _task });
        drop(twice);
    }
}

fn take_seek_block(engine: &dyn EngineApi) -> Vec<u64> {
    let mut numbers = Vec::with_capacity(SEEK_BLOCK);
    for _ in 0..SEEK_BLOCK {
        numbers.push(engine.next_seek_sequence());
    }
    numbers.sort_unstable();
    numbers
}

async fn forward<T, F>(
    mut receiver: watch::Receiver<Arc<T>>,
    ack: Arc<AckFlow>,
    outbox: Arc<Outbox>,
    kind: &'static str,
    build: F,
) where
    T: PartialEq + MaybeSend + MaybeSync + 'static,
    F: Fn(u64, Arc<T>) -> Down + MaybeSend,
{
    let mut current = receiver.borrow_and_update().clone();
    let mut seq = 0u64;
    loop {
        seq = seq.wrapping_add(1);
        if protocol::send(&outbox, &build(seq, current.clone()), kind) {
            ack.wait_for(seq).await;
        }
        match next_value(&mut receiver, &current).await {
            Some(next) => current = next,
            None => return,
        }
    }
}

async fn next_value<T: PartialEq>(receiver: &mut watch::Receiver<Arc<T>>, sent: &Arc<T>) -> Option<Arc<T>> {
    loop {
        match receiver.has_changed() {
            Ok(false) => {
                if receiver.changed().await.is_err() {
                    return None;
                }
            }
            Ok(true) => {}
            Err(_) => return None,
        }
        let next = receiver.borrow_and_update().clone();
        if next.as_ref() != sent.as_ref() {
            return Some(next);
        }
    }
}
