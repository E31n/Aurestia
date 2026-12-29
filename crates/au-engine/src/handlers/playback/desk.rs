//! The one task that owns the player. Whatever happens to it comes in here, one after the other.

use std::collections::BTreeMap;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use au_contracts::audio::{AudioEvent, AudioEvents};
use au_contracts::engine::{ItemOrigin, PlayTarget, PlaybackIntent, QueueEntry, SleepMode};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, TrackId};
use au_contracts::model::Track;
use au_contracts::provider::Providers;
use au_contracts::rt::{BoxFut, TaskHandle};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};

use super::find::find;
use super::message::{Answer, Effect, Input, Question};
use super::player::{Around, Player, Until};
use crate::handlers::practice::Output;
use crate::handlers::queue::songs;
use crate::spine::EngineCx;

/// Where the player is, for everybody who has something to tell it or wants to know something. The task alone changes
/// it.
pub struct Desk {
    to: UnboundedSender<Input>,
    /// Until the task takes it.
    from: Mutex<Option<UnboundedReceiver<Input>>>,
    /// Only locked for as long as a thought takes, never while the backend or anybody else is called.
    player: Mutex<Player>,
}

impl Default for Desk {
    fn default() -> Self {
        let (to, from) = mpsc::unbounded_channel();
        Self {
            to,
            from: Mutex::new(Some(from)),
            player: Mutex::default(),
        }
    }
}

impl Desk {
    pub fn of(cx: &EngineCx) -> Arc<Self> {
        cx.state()
    }

    /// Returns at once. Nothing gets lost and the order stays.
    pub fn send(&self, input: Input) -> Result<(), CoreError> {
        let stopped = |_| CoreError::new(ErrorCode::Internal, "the player has stopped");
        self.to.send(input).map_err(stopped)
    }

    /// Also when the player has stopped: then it is as it was at the end.
    pub fn look<T>(&self, look: impl FnOnce(&Player) -> T) -> T {
        look(&lock(&self.player))
    }
}

/// Also after a panic: whoever comes then only reads what was there before it.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the backend holds of the engine. It is only the end of a queue, so the two do not keep each other alive.
struct Ears(UnboundedSender<Input>);

impl AudioEvents for Ears {
    fn on(&self, event: AudioEvent) {
        let _ = self.0.send(Input::Audio(event)); // the engine has stopped
    }
}

pub fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let desk = Desk::of(cx);
    let inbox = lock(&desk.from).take()?;
    cx.audio.start(Arc::new(Ears(desk.to.clone())));
    Some(cx.spawn(run(cx.clone(), desk, inbox)))
}

async fn run(cx: EngineCx, desk: Arc<Desk>, mut inbox: UnboundedReceiver<Input>) {
    let mut worker = Worker {
        cx: cx.clone(),
        desk: desk.clone(),
        jobs: BTreeMap::new(),
        output: Output::default(),
        cache_slots: None,
    };
    let mut settings = cx.slices.settings.watch();
    let profiles = crate::handlers::sound::for_player(&cx).await;
    let outputs = cx.audio.outputs();
    worker.turn(|player| player.open(outputs, profiles));

    let mut stopping = pin!(cx.stopping());
    let mut library = cx.slices.library.watch();
    let mut revision = library.borrow_and_update().revision;
    let mut alarm: Option<Alarm> = None;
    let saver =
        |settings: &au_contracts::engine::SettingsSlice| settings.data_saver() && !settings.privacy_offline_only();
    let mut data_saver = saver(&cx.slices.settings.get());
    // Stop After Current can arrive after discovery has already appended the next song.
    let autoplay_enabled = || cx.slices.settings.get().autoplay() && !cx.slices.playback.get().stop_after_current;
    let mut autoplay = autoplay_enabled();
    loop {
        let first = tokio::select! {
            biased;
            () = &mut stopping => break,
            Some(input) = inbox.recv() => input,
            Ok(()) = settings.changed() => {
                let prefs = settings.borrow_and_update();
                let next = saver(&prefs);
                if desk.look(|player| player.around.shuffle_rules) == prefs.shuffle_rules() && data_saver == next {
                    continue;
                }
                data_saver = next;
                Input::LookAgain
            }
            Ok(()) = library.changed() => {
                let old = std::mem::replace(&mut revision, library.borrow_and_update().revision);
                if old == revision {
                    continue; // it only counts something
                }
                Input::LibraryChanged
            }
            () = rings(&mut alarm) => {
                alarm = None;
                Input::Alarm
            }
        };
        let news = worker.take_in(Some(first), &mut inbox);
        let due = worker.output.tick(&cx);
        let enabled = autoplay_enabled();
        let disabled = std::mem::replace(&mut autoplay, enabled) && !enabled;
        worker.turn(|player| {
            if disabled {
                player.discard_autoplay();
            }
            news.into_iter().for_each(|input| player.step(input));
            if due {
                player.step(Input::Playback(PlaybackIntent::Pause));
            }
            player.settle();
        });
        if due {
            worker.output.restore(&cx);
        }
        let at = desk.look(Player::alarm).into_iter().chain(worker.output.next).min();
        if alarm.as_ref().map(|alarm| alarm.at) != at {
            alarm = at.map(|at| Alarm::at(&cx, at));
        }
    }

    let news = worker.take_in(None, &mut inbox);
    worker.turn(|player| {
        news.into_iter().for_each(|input| player.step(input));
        player.close();
    });
}

/// Wakes the player when it waits for nothing but time.
struct Alarm {
    at: u64,
    sleep: BoxFut<'static, ()>,
}

impl Alarm {
    fn at(cx: &EngineCx, at: u64) -> Self {
        let sleep = cx.rt.sleep_ms(at.saturating_sub(cx.rt.mono_ms()));
        Self { at, sleep }
    }
}

async fn rings(alarm: &mut Option<Alarm>) {
    match alarm {
        Some(alarm) => alarm.sleep.as_mut().await,
        None => std::future::pending().await,
    }
}

struct Worker {
    cx: EngineCx,
    desk: Arc<Desk>,
    /// What the player waits for. A task ends when it is taken out of here.
    jobs: BTreeMap<u64, TaskHandle>,
    output: Output,
    cache_slots: Option<au_audio::bytes::CacheWindow>,
}

impl Worker {
    /// `first` and all that waits behind it.
    fn take_in(&mut self, first: Option<Input>, inbox: &mut UnboundedReceiver<Input>) -> Vec<Input> {
        let mut news = Vec::from_iter(first);
        news.extend(std::iter::from_fn(|| inbox.try_recv().ok()));
        for input in &news {
            if let Input::Answer { job, .. } = input {
                self.jobs.remove(job);
            }
        }
        news
    }

    /// Lets the player think, shows the result, and only then does what it wants done: the backend may answer from
    /// inside the call.
    fn turn(&mut self, think: impl FnOnce(&mut Player)) {
        let around = around(&self.cx);
        let mut player = lock(&self.desk.player);
        player.update_around(around);
        think(&mut player);
        player.keep_time();
        player.show(&self.cx.slices);
        let effects = player.effects();
        let slots = player.cache_slots();
        drop(player);
        if slots != self.cache_slots
            && let Some(window) = slots
        {
            self.cache_slots = slots;
            crate::handlers::downloads::follow(&self.cx, window);
        }
        self.output.sync_loop(&self.cx);
        for effect in effects {
            self.perform(effect);
        }
    }

    fn perform(&mut self, effect: Effect) {
        let cx = &self.cx;
        match effect {
            Effect::Load {
                mut item,
                start_ms,
                autoplay,
            } => {
                if let Some(slot) = self.cache_slots.map(|window| window.current)
                    && slot.token == item.token
                    && slot.original
                    && matches!(item.source, au_contracts::provider::StreamSource::Http { .. })
                    && let Some(local) = crate::handlers::downloads::prepared(cx, slot)
                {
                    item.source = local;
                }
                cx.audio.load(item, start_ms, autoplay);
            }
            Effect::Preload(item) => cx.audio.preload_next(item),
            Effect::Play => cx.audio.play(),
            Effect::Pause => cx.audio.pause(),
            Effect::Stop => cx.audio.stop(),
            Effect::Seek { token, ms, seq } => cx.audio.seek(token, ms, seq),
            Effect::Dsp(dsp) => cx.audio.set_dsp(self.output.adjust(dsp)),
            Effect::Ambient(layers) => cx.audio.set_ambient(layers),
            Effect::Output(device) => cx.audio.set_output(device),
            Effect::Tell(event) => cx.emit(event),
            Effect::Say(notice) => cx.notice(*notice),
            Effect::Report(error) => cx.report(&error),
            Effect::BroughtBack(done) => {
                let _ = done.send(Ok(())); // whoever asked has gone
            }
            Effect::Ask { job, question } => self.ask(job, question),
            Effect::Forget(job) => drop(self.jobs.remove(&job)),
        }
    }

    /// In a task of its own, so that no source and no database keeps the player from hearing the user.
    fn ask(&mut self, job: u64, question: Question) {
        let (cx, to) = (self.cx.clone(), self.desk.to.clone());
        let task = self.cx.spawn(async move {
            let known = |song: &Track| {
                let _ = to.send(Input::Song(Box::new(song.clone())));
            };
            let answer = answer(&cx, question, known).await;
            let _ = to.send(Input::Answer { job, answer }); // the player has stopped
        });
        self.jobs.insert(job, task);
    }
}

/// Whatever ends the task ends the music, also when that is a panic: nobody could pause it any more.
impl Drop for Worker {
    fn drop(&mut self) {
        self.cx.audio.stop();
    }
}

fn around(cx: &EngineCx) -> Around {
    let now = cx.slices.playback.get();
    let sleep = now.sleep.map(|sleep| sleep.mode);
    Around {
        mono_ms: cx.rt.mono_ms(),
        unix_ms: cx.rt.unix_ms(),
        shuffle_rules: cx.slices.settings.get().shuffle_rules(),
        loops: now.loop_range.is_some(),
        until: Until {
            this_song: now.stop_after_current || sleep == Some(SleepMode::EndOfTrack),
            this_queue: sleep == Some(SleepMode::EndOfQueue),
        },
    }
}

// ---- what takes time ----------------------------------------------------------------------------------------

async fn answer(cx: &EngineCx, question: Question, known: impl Fn(&Track)) -> Answer {
    match question {
        Question::Find(search) => Answer::Found(find(cx, search, known).await.map(Box::new)),
        Question::Measure { token, path, format } => {
            Answer::Measured(token, super::duration::measure(path, format, cx.rt.as_ref()).await)
        }
        Question::Expand(what) => Answer::Expanded(cx.library().expand(&what).await),
        Question::More(heard) => Answer::More(more(cx, cx.more(&heard).await, ItemOrigin::Autoplay).await),
        Question::Refill { seed, heard, skipped } => {
            Answer::More(more(cx, cx.refill(seed, &heard, skipped).await, ItemOrigin::Context).await)
        }
        Question::Songs { round, ids } => Answer::Songs {
            round,
            songs: songs::read(cx, ids).await,
        },
        Question::Health(source) => Answer::Health(is_well(cx, source).await),
    }
}

/// The library makes entries of these songs, as of everything else that is played.
async fn more(cx: &EngineCx, songs: Vec<TrackId>, origin: ItemOrigin) -> Vec<QueueEntry> {
    if songs.is_empty() {
        return Vec::new();
    }
    let list = cx.library().expand(&PlayTarget::Tracks(songs)).await;
    let mut list = list.unwrap_or_else(|error| {
        tracing::debug!(code = ?error.code, "nothing goes on: {}", error.message);
        Vec::new()
    });
    for entry in &mut list {
        entry.origin = origin;
    }
    list
}

async fn is_well(cx: &EngineCx, source: SourceId) -> bool {
    match cx.providers.get(source) {
        Some(provider) => provider.health().await.is_ok(),
        None => false, // it was switched off
    }
}
