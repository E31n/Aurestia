//! Several queues. The player owns the live entries. Inactive ones are kept in memory for pages and switches.
//! The session task serializes switches with its writes, so an old position cannot arrive after a switch.

mod switch;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use au_contracts::audio::DspSettings;
use au_contracts::engine::{QueueIntent, QueueSummary};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::QueueId;
use au_contracts::rt::TaskHandle;
use au_queue::contexts::Contexts;
use au_store::queues::LoadedQueue;
use tokio::sync::{mpsc, oneshot};

use super::playback::Saved;
use super::queue::{entries::Page, songs};
use crate::session::{self, Keeping};
use crate::spine::EngineCx;

struct Record {
    saved: Option<Saved>,
    revision: u64,
    seed: u64,
}

type Catalog = Contexts<Record>;

#[derive(Default)]
struct Shared {
    queues: OnceLock<Mutex<Catalog>>,
    to: OnceLock<mpsc::UnboundedSender<Request>>,
}

impl Shared {
    fn lock(&self) -> Result<MutexGuard<'_, Catalog>, CoreError> {
        let queues = self.queues.get().ok_or_else(missing)?;
        Ok(queues.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

fn missing() -> CoreError {
    CoreError::new(ErrorCode::NotFound, "no such queue")
}

pub(crate) struct Request {
    intent: QueueIntent,
    done: oneshot::Sender<Result<(), CoreError>>,
}

impl Request {
    pub(crate) async fn apply(self, cx: &EngineCx, keeping: &mut Keeping) {
        let result = switch::apply(cx, self.intent, keeping).await;
        refresh(cx);
        let _ = self.done.send(result);
    }
}

/// Register before the session begins loading, so an early intent waits for restoration.
pub(crate) fn requests(cx: &EngineCx) -> mpsc::UnboundedReceiver<Request> {
    let (to, from) = mpsc::unbounded_channel();
    let _ = cx.state::<Shared>().to.set(to);
    from
}

pub(crate) fn start(_cx: &EngineCx) -> Option<TaskHandle> {
    // The listener is the session writer.
    None
}

pub(crate) async fn handle(cx: &EngineCx, intent: QueueIntent) -> Result<(), CoreError> {
    let state = cx.state::<Shared>();
    let to = state.to.get().ok_or_else(missing)?;
    let (done, reply) = oneshot::channel();
    let stopped = || CoreError::new(ErrorCode::Cancelled, "the session has stopped");
    to.send(Request { intent, done }).map_err(|_| stopped())?;
    reply.await.map_err(|_| stopped())?
}

fn empty(id: QueueId, name: String, icon: String) -> (QueueSummary, Record) {
    let summary = QueueSummary {
        id,
        name,
        icon,
        count: 0,
        current_title: None,
        position_ms: 0,
        speed: 1.0,
    };
    let record = Record {
        saved: None,
        revision: 0,
        seed: 0,
    };
    (summary, record)
}

pub(crate) fn first(cx: &EngineCx, id: QueueId, name: String, icon: String) {
    let (summary, record) = empty(id, name, icon);
    let _ = cx
        .state::<Shared>()
        .queues
        .set(Mutex::new(Contexts::new(summary, record)));
}

/// Reuse the session's one read. Only the current titles of the other queues need looking up.
pub(crate) async fn restore(cx: &EngineCx, rows: &[LoadedQueue], active: QueueId) -> Result<(), CoreError> {
    let current = |row: &LoadedQueue| {
        let ordinal = row.current?;
        row.base
            .iter()
            .find(|slot| slot.ordinal == ordinal)
            .map(|slot| slot.entry.track)
    };
    let ids = rows.iter().filter(|row| row.id != active).filter_map(current).collect();
    let titles: HashMap<_, _> = songs::read(cx, ids)
        .await
        .into_iter()
        .filter_map(|(id, song)| Some((id, song?.title)))
        .collect();
    let mut records = rows.iter().map(|row| {
        let summary = QueueSummary {
            id: row.id,
            name: row.name.clone(),
            icon: row.icon.clone(),
            count: row.base.len() as u32,
            current_title: current(row).and_then(|id| titles.get(&id).cloned()),
            position_ms: row.position_ms,
            speed: row.speed,
        };
        let record = Record {
            saved: (row.id != active).then(|| session::saved_of(row, DspSettings::default())),
            revision: 0,
            seed: row.seed,
        };
        (summary, record)
    });
    let (summary, record) = records.next().ok_or_else(missing)?;
    let mut queues = Contexts::new(summary, record);
    for (summary, record) in records {
        queues.create(summary, record)?;
    }
    queues.switch(active)?;
    let _ = cx.state::<Shared>().queues.set(Mutex::new(queues));
    Ok(())
}

/// Use the published clock anchor so that writing summaries cannot itself make time pass.
pub(crate) fn refresh(cx: &EngineCx) {
    let state = cx.state::<Shared>();
    let Ok(mut queues) = state.lock() else { return };
    let live = cx.slices.queue.get();
    let playback = cx.slices.playback.get();
    if let Ok((summary, _)) = queues.get_mut(live.active) {
        summary.count = live.count;
        summary.current_title = live.current.as_ref().map(|item| item.title.clone());
        summary.position_ms = playback.position_ms;
        summary.speed = playback.dsp.speed;
    }
    let list: Vec<_> = queues.list().cloned().collect();
    drop(queues);
    if live.queues != list {
        cx.slices.queue.update(|slice| slice.queues = list);
    }
}

pub(crate) fn page(cx: &EngineCx, id: QueueId, offset: u32, limit: u32) -> Result<Page, CoreError> {
    let state = cx.state::<Shared>();
    let queues = state.lock()?;
    let record = queues.get(id)?;
    let saved = record.saved.as_ref().ok_or_else(missing)?;
    // Ordinals can have gaps, and their numeric order need not be either of the two queue orders.
    let slots: HashMap<_, _> = saved.entries.iter().map(|slot| (slot.ordinal, &slot.entry)).collect();
    let entries = saved
        .play_order
        .iter()
        .skip(offset as usize)
        .take(limit as usize)
        .filter_map(|ordinal| Some((*ordinal, (*slots.get(ordinal)?).clone())))
        .collect();
    Ok(Page {
        queue: id,
        entries,
        total: saved.play_order.len() as u32,
        revision: record.revision,
    })
}
