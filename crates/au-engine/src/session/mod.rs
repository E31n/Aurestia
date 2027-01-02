//! Continues where it stopped: what played, where it was, and how it sounded.

use std::future::pending;
use std::pin::pin;

use au_contracts::audio::DspSettings;
use au_contracts::engine::{PlayStatus, RepeatMode, SettingKey, ShuffleMode};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::QueueId;
use au_contracts::rt::TaskHandle;
use au_queue::order::Slot;
use au_store::db::Db;
use au_store::queues::{LoadedQueue, QueueItems, QueueRepo, QueueSlot};
use au_store::settings::SettingsRepo;

use crate::handlers::playback::{self, Saved};
use crate::handlers::queues;
use crate::spine::{EngineCx, Hold};

/// While the music plays, its place is kept at least this often.
const EVERY_MS: u64 = 5_000;
/// A jump of the shown time by more than this, without another song beginning, is a seek.
const SEEK_JUMP_MS: u32 = 50;
/// The queue a new database starts with: the player begins with the same number.
const FIRST_NAME: &str = "Queue";
const FIRST_ICON: &str = "music";

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let db = Db::clone(cx.db().ok()?);
    let hold = cx.hold();
    let requests = queues::requests(cx);
    Some(cx.spawn(run(cx.clone(), db, hold, requests)))
}

type Requests = tokio::sync::mpsc::UnboundedReceiver<queues::Request>;

async fn run(cx: EngineCx, db: Db, hold: Hold, requests: Requests) {
    let found = tokio::select! {
        biased;
        () = cx.stopping() => None,
        found = try_restore(&cx, &db) => Some(found),
    };
    let Some((seed, applied)) = found else { return };
    keep(cx, db, seed, applied, hold, requests).await;
}

/// Reads what was there, puts it into the player, and answers whether that worked. A database that has never
/// been used gets its one empty queue, so that the first save has something to go to.
async fn try_restore(cx: &EngineCx, db: &Db) -> (u64, bool) {
    match restore(cx, db).await {
        Ok(found) => found,
        Err(error) => {
            tracing::warn!(
                code = ?error.code,
                "the session could not be read: {}",
                error.message
            );
            (0, false)
        }
    }
}

async fn restore(cx: &EngineCx, db: &Db) -> Result<(u64, bool), CoreError> {
    let repo = QueueRepo::new(db.clone());
    let queues = repo.load_all().await?;
    let dsp = read_dsp(db).await?;
    let now = cx.rt.unix_ms();
    if let Some(queue) = queues.iter().find(|queue| queue.active).or(queues.last()) {
        let seed = queue.seed;
        let saved = saved_of(queue, dsp);
        queues::restore(cx, &queues, queue.id).await?;
        let applied = bring_back(cx, saved).await;
        return Ok((seed, applied));
    }
    let id = repo.create(FIRST_NAME.to_owned(), FIRST_ICON.to_owned(), now).await?;
    let saved = Saved {
        queue: id,
        entries: Vec::new(),
        play_order: Vec::new(),
        current: None,
        position_ms: 0,
        shuffle: ShuffleMode::Off,
        repeat: RepeatMode::Off,
        dsp,
    };
    let applied = bring_back(cx, saved).await;
    queues::first(cx, id, FIRST_NAME.to_owned(), FIRST_ICON.to_owned());
    Ok((0, applied))
}

async fn bring_back(cx: &EngineCx, saved: Saved) -> bool {
    match playback::bring_back(cx, saved, false).await {
        Ok(()) => true,
        Err(error) => {
            if matches!(error.code, ErrorCode::Conflict | ErrorCode::Cancelled) {
                tracing::debug!(
                    code = ?error.code,
                    "the session was not brought back: {}",
                    error.message
                );
            } else {
                tracing::warn!(
                    code = ?error.code,
                    "the session was not brought back: {}",
                    error.message
                );
            }
            false
        }
    }
}

async fn read_dsp(db: &Db) -> Result<DspSettings, CoreError> {
    let value = SettingsRepo::new(db.clone()).get(SettingKey::PlaybackDsp).await?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

pub(crate) fn saved_of(queue: &LoadedQueue, mut dsp: DspSettings) -> Saved {
    dsp.speed = queue.speed;
    Saved {
        queue: queue.id,
        entries: queue.base.iter().map(saved_slot).collect(),
        play_order: queue.play.clone(),
        current: queue.current,
        position_ms: queue.position_ms,
        shuffle: queue.shuffle,
        repeat: queue.repeat,
        dsp,
    }
}

fn saved_slot(slot: &QueueSlot) -> Slot {
    Slot {
        ordinal: slot.ordinal,
        entry: slot.entry.clone(),
    }
}

fn queue_slot(slot: &Slot) -> QueueSlot {
    QueueSlot {
        ordinal: slot.ordinal,
        entry: slot.entry.clone(),
    }
}

// ---- keeping it ----------------------------------------------------------------------------------------------

/// What the database has, as far as this session knows. It decides what has to be written.
pub(crate) struct Keeping {
    queue: QueueId,
    revision: u64,
    shuffle: ShuffleMode,
    repeat: RepeatMode,
    current: Option<u32>,
    dsp: DspSettings,
    seed: u64,
}

impl Keeping {
    /// An earlier play or edit can reach the player before its slice reaches this listener.
    pub(crate) async fn flush_order(&self, cx: &EngineCx, saved: &Saved, revision: u64) -> Result<(), CoreError> {
        if self.queue != saved.queue
            || self.revision != revision
            || self.shuffle != saved.shuffle
            || self.repeat != saved.repeat
        {
            write_items(cx, cx.db()?, saved, self.seed).await?;
        }
        Ok(())
    }

    pub(crate) fn switched(&mut self, saved: &Saved, seed: u64, revision: u64) {
        self.queue = saved.queue;
        self.revision = revision;
        self.shuffle = saved.shuffle;
        self.repeat = saved.repeat;
        self.current = saved.current;
        self.seed = seed;
    }
}

async fn keep(cx: EngineCx, db: Db, seed: u64, applied: bool, hold: Hold, mut requests: Requests) {
    let mut playback = cx.slices.playback.watch();
    let mut queue = cx.slices.queue.watch();
    let mut last_play = playback.borrow_and_update().clone();
    let last_queue = queue.borrow_and_update().clone();
    let mut keeping = Keeping {
        queue: last_queue.active,
        revision: last_queue.revision,
        shuffle: last_queue.shuffle,
        repeat: last_queue.repeat,
        current: last_queue.current.as_ref().map(|item| item.ordinal),
        dsp: last_play.dsp.clone(),
        seed,
    };
    // The user was faster than the restore, so what plays now is not what the database has.
    if !applied
        && (last_queue.revision > 0 || last_queue.count > 0 || last_queue.current.is_some())
        && let Some(saved) = save_whole(&cx, &db, keeping.seed).await
    {
        keeping.queue = saved.queue;
        keeping.revision = last_queue.revision;
        keeping.shuffle = last_queue.shuffle;
        keeping.repeat = last_queue.repeat;
        keeping.current = saved.current;
    }
    queues::refresh(&cx);
    drop(hold);
    let unfinished =
        last_play.position_ms > 0 && (last_play.duration_ms == 0 || last_play.position_ms < last_play.duration_ms);
    // A phone never starts to play by itself. It only loads the song, so that play is heard at once.
    let only_loads = cfg!(target_os = "android");
    if !cfg!(target_family = "wasm")
        && applied
        && last_play.status == PlayStatus::Paused
        && last_play.track.is_some()
        && (unfinished || only_loads)
    {
        let owner = cx.clone();
        let play = last_play.play;
        let ms = last_play.position_ms;
        cx.spawn(async move {
            tokio::select! {
                biased;
                () = owner.stopping() => {}
                () = owner.startup_complete() => {
                    if !owner.controls_another() {
                        playback::restored(&owner, play, ms, !only_loads);
                    }
                }
            }
        })
        .detach();
    }
    let mut next_tick = (last_play.status == PlayStatus::Playing).then(|| cx.rt.mono_ms() + EVERY_MS);
    let mut stopping = pin!(cx.stopping());
    loop {
        tokio::select! {
            biased;
            () = &mut stopping => {
                finish(&cx, &db, &keeping).await;
                return;
            }
            Ok(()) = playback.changed() => {
                let new_play = playback.borrow_and_update().clone();
                let now = cx.rt.mono_ms();
                if new_play.dsp.speed != last_play.dsp.speed {
                    save_speed(&db, keeping.queue, new_play.dsp.speed).await;
                }
                if new_play.dsp != last_play.dsp {
                    match save_dsp(&db, &new_play.dsp).await {
                        Ok(()) => keeping.dsp = new_play.dsp.clone(),
                        Err(error) => warn_save("sound", &error),
                    }
                }
                let track_changed = new_play.play != last_play.play;
                let seeked = new_play.seek_sequence > last_play.seek_sequence
                    || new_play.position_at(now).abs_diff(last_play.position_at(now)) > SEEK_JUMP_MS;
                let left_playing = last_play.status == PlayStatus::Playing && new_play.status != PlayStatus::Playing;
                let queue_now = queue.borrow().clone();
                if track_changed {
                    // The queue slice waits until all songs on the screen are known. What it still says might be
                    // the song before; its own change then saves the new entry.
                    let in_sync = queue_now.current.as_ref().map(|item| item.track)
                        == new_play.track.as_ref().map(|track| track.id);
                    if let Some(item) = queue_now.current.as_ref().filter(|_| in_sync) {
                        save_place(&db, queue_now.active, item.ordinal, new_play.position_at(now), &mut keeping)
                            .await;
                        if new_play.status == PlayStatus::Playing {
                            next_tick = Some(now + EVERY_MS);
                        }
                    }
                } else if (seeked || left_playing)
                    && let Some(item) = queue_now.current.as_ref()
                {
                    save_place(&db, queue_now.active, item.ordinal, new_play.position_at(now), &mut keeping).await;
                    if new_play.status == PlayStatus::Playing {
                        next_tick = Some(now + EVERY_MS);
                    }
                }
                if new_play.status != PlayStatus::Playing {
                    next_tick = None;
                } else if next_tick.is_none() {
                    next_tick = Some(now + EVERY_MS);
                }
                last_play = new_play;
                queues::refresh(&cx);
            }
            Ok(()) = queue.changed() => {
                let new_queue = queue.borrow_and_update().clone();
                queues::refresh(&cx);
                let whole = new_queue.revision != keeping.revision
                    || new_queue.shuffle != keeping.shuffle
                    || new_queue.repeat != keeping.repeat
                    || new_queue.active != keeping.queue;
                if whole {
                    if let Some(saved) = save_whole(&cx, &db, keeping.seed).await {
                        keeping.queue = saved.queue;
                        keeping.revision = new_queue.revision;
                        keeping.shuffle = new_queue.shuffle;
                        keeping.repeat = new_queue.repeat;
                        keeping.current = saved.current;
                    }
                } else if let Some(item) = new_queue.current.as_ref()
                    && Some(item.ordinal) != keeping.current
                {
                    let now = cx.rt.mono_ms();
                    let ms = playback.borrow().position_at(now);
                    save_place(&db, new_queue.active, item.ordinal, ms, &mut keeping).await;
                    if playback.borrow().status == PlayStatus::Playing {
                        next_tick = Some(now + EVERY_MS);
                    }
                }
            }
            Some(request) = requests.recv() => request.apply(&cx, &mut keeping).await,
            () = tick_at(&cx, next_tick) => {
                let now = cx.rt.mono_ms();
                // A change can arrive between select! polling the watchers and this
                // tick. Leave it unread so the next iteration still saves order and DSP.
                let q = queue.borrow().clone();
                let play = playback.borrow().clone();
                if let Some(item) = q.current.as_ref() {
                    save_place(&db, q.active, item.ordinal, play.position_at(now), &mut keeping).await;
                }
                next_tick = if play.status == PlayStatus::Playing {
                    Some(now + EVERY_MS)
                } else {
                    None
                };
            }
        }
    }
}

async fn tick_at(cx: &EngineCx, at: Option<u64>) {
    match at {
        Some(at) => cx.rt.sleep_ms(at.saturating_sub(cx.rt.mono_ms())).await,
        None => pending::<()>().await,
    }
}

async fn save_dsp(db: &Db, dsp: &DspSettings) -> Result<(), CoreError> {
    let value = serde_json::to_value(dsp).map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))?;
    SettingsRepo::new(db.clone()).set(SettingKey::PlaybackDsp, value).await
}

async fn save_speed(db: &Db, queue: QueueId, speed: f32) {
    if let Err(error) = QueueRepo::new(db.clone()).save_speed(queue, speed).await {
        warn_save("speed", &error);
    }
}

async fn save_place(db: &Db, queue: QueueId, ordinal: u32, position_ms: u32, keeping: &mut Keeping) {
    if let Err(error) = QueueRepo::new(db.clone())
        .save_position(queue, ordinal, position_ms)
        .await
    {
        warn_save("position", &error);
        return;
    }
    keeping.current = Some(ordinal);
}

async fn save_whole(cx: &EngineCx, db: &Db, seed: u64) -> Option<Saved> {
    let saved = playback::saved(cx);
    match write_items(cx, db, &saved, seed).await {
        Ok(()) => Some(saved),
        Err(error) => {
            warn_save("queue", &error);
            None
        }
    }
}

async fn write_items(cx: &EngineCx, db: &Db, saved: &Saved, seed: u64) -> Result<(), CoreError> {
    let items = QueueItems {
        base: saved.entries.iter().map(queue_slot).collect(),
        play: saved.play_order.clone(),
        current: saved.current,
        position_ms: saved.position_ms,
        shuffle: saved.shuffle,
        repeat: saved.repeat,
        seed,
        speed: saved.dsp.speed,
    };
    QueueRepo::new(db.clone())
        .save_items(saved.queue, items, cx.rt.unix_ms())
        .await
}

/// The player has stopped already: its last position is there to write.
async fn finish(cx: &EngineCx, db: &Db, keeping: &Keeping) {
    let queue = cx.slices.queue.get();
    let whole = queue.revision != keeping.revision
        || queue.shuffle != keeping.shuffle
        || queue.repeat != keeping.repeat
        || queue.active != keeping.queue;
    let written = if whole {
        save_whole(cx, db, keeping.seed).await
    } else {
        None
    };
    let wrote = written.is_some();
    let saved = written.unwrap_or_else(|| playback::saved(cx));
    if !wrote && let Some(ordinal) = saved.current {
        match QueueRepo::new(db.clone())
            .save_position(saved.queue, ordinal, saved.position_ms)
            .await
        {
            Ok(()) => {}
            Err(error) => warn_save("position", &error),
        }
    }
    if !wrote && saved.dsp.speed != keeping.dsp.speed {
        save_speed(db, saved.queue, saved.dsp.speed).await;
    }
    if saved.dsp != keeping.dsp
        && let Err(error) = save_dsp(db, &saved.dsp).await
    {
        warn_save("sound", &error);
    }
}

fn warn_save(what: &str, error: &CoreError) {
    tracing::warn!(part = what, code = ?error.code, "the session was not saved: {}", error.message);
}
