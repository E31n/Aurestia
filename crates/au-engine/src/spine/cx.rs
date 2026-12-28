//! What a module works with.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use au_contracts::audio::AudioBackend;
use au_contracts::engine::{Intent, Notice, NoticeLevel, SystemWarning, UiRequest};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::platform::{Files, Platform};
use au_contracts::rt::{MaybeSend, MaybeSync, Runtime};
use au_net::http::Net;
use au_store::db::Db;
use tokio::sync::{mpsc, watch};

use super::builder::{Hooks, ProviderFactories};
use super::event::{Bus, Event};
use super::inbox::Inbox;
use super::line::Line;
use super::part::{Domain, Part};
use super::providers::ProviderSet;
use super::slices::{Frames, Publishers};
use super::table::{self, Modules};
use super::tasks::Tasks;
use super::{lock, not_here_yet, notices, system};

/// The parts of the engine, and the ways to tell something to the screens and to other modules.
///
/// A copy is cheap and means the same engine. Each belongs to one module, so that everybody knows whose task it is that
/// ends or panics.
#[derive(Clone)]
pub struct EngineCx {
    /// Time and sleeping. Tasks begin with [`spawn`](Self::spawn).
    pub rt: Arc<dyn Runtime>,
    pub platform: Arc<dyn Platform>,
    pub files: Arc<dyn Files>,
    pub audio: Arc<dyn AudioBackend>,
    pub factories: Arc<ProviderFactories>,
    pub hooks: Hooks,
    /// What is true now. Everybody reads it, and changes what is theirs.
    pub slices: Arc<Publishers>,
    /// What the tiles of the lobby show.
    pub frames: Arc<Frames>,
    pub providers: Arc<ProviderSet>,
    pub(super) db: Option<Db>,
    pub(super) net: Option<Arc<Net>>,
    pub(super) part: Part,
    pub(super) shared: Arc<Shared>,
}

impl EngineCx {
    /// The module this belongs to.
    pub fn part(&self) -> Part {
        self.part
    }

    /// The same for another module.
    pub(super) fn of(&self, part: Part) -> Self {
        Self { part, ..self.clone() }
    }

    fn missing_database() -> CoreError {
        CoreError::new(ErrorCode::Unsupported, "this engine has no database")
    }

    /// The desktop can still start when the library failed to open.
    pub fn db(&self) -> Result<&Db, CoreError> {
        self.db.as_ref().ok_or_else(Self::missing_database)
    }

    /// Only an engine in a test can be without one.
    pub fn net(&self) -> Result<&Arc<Net>, CoreError> {
        let missing = || CoreError::new(ErrorCode::Unsupported, "this engine has no network");
        self.net.as_ref().ok_or_else(missing)
    }

    /// What a module remembers from one call to the next, made with `Default` when it is needed first. The type is its
    /// name, so with a type of its own no other module can touch it.
    pub fn state<T: Default + MaybeSend + MaybeSync + 'static>(&self) -> Arc<T> {
        let mut states = lock(&self.shared.states);
        let state = states
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(Arc::<T>::default()));
        state.downcast_ref::<Arc<T>>().cloned().unwrap_or_default()
    }

    /// Asks for something as a screen does. It is carried out later, by the module it is for.
    pub fn dispatch(&self, intent: Intent) {
        let Some((domain, part)) = self.destination(&intent) else {
            return self.report(&not_here_yet());
        };
        if !self.shared.inbox(domain).push(part, intent) {
            tracing::debug!(part = part.name(), "too late, the engine has stopped");
        }
    }

    /// While another device is controlled, everything for the player is meant for that one.
    fn destination(&self, intent: &Intent) -> Option<(Domain, Part)> {
        if matches!(intent, Intent::Playback(_) | Intent::Queue(_)) && self.controls_another() {
            Some((Domain::Connect, Part::Connect))
        } else {
            table::owner(intent)
        }
    }

    pub(super) fn controls_another(&self) -> bool {
        self.slices.connect.get().controlling.is_some() && !self.of(Part::Connect).is_off()
    }

    /// Everything that happens from now on, in order, until this module shall stop. Call it in `start`, not inside the
    /// task: then nothing is missing of what others tell when they begin.
    pub fn listen(&self) -> mpsc::UnboundedReceiver<Event> {
        self.shared.bus.listen(self.part)
    }

    /// Tells every listener, now or when it gets to it.
    pub fn emit(&self, event: Event) {
        self.shared.bus.emit(&event);
    }

    /// A short message for the user. [`notice`](super::notice) makes one.
    pub fn notice(&self, notice: Notice) {
        self.shared.notices.push(notice);
    }

    /// Tells the user what went wrong. What was stopped on purpose is not worth a word.
    pub fn report(&self, error: &CoreError) {
        if let Some(notice) = notices::of_error(error) {
            tracing::warn!(part = self.part.name(), code = ?error.code, "{}", error.message);
            // A library made by a newer build can fail to open. Only replace
            // the database sentinel, leaving unrelated unsupported actions alone.
            if self.db.is_none() && error == &Self::missing_database() {
                self.notice(notices::notice(NoticeLevel::Error, "spine.library-unavailable"));
            } else {
                self.notice(notice);
            }
        }
    }

    /// Something that only a screen can do.
    pub fn request(&self, request: UiRequest) {
        self.shared.requests.push(request);
    }

    /// Something that lasts until the app starts again. It stays in the system slice.
    pub fn warn(&self, warning: SystemWarning) {
        lock(&self.shared.warnings).push(warning);
        system::refresh(self);
    }
}

#[cfg(not(target_family = "wasm"))]
type Thing = Box<dyn Any + Send>;
#[cfg(target_family = "wasm")]
type Thing = Box<dyn Any>;

/// What all copies of an [`EngineCx`] have in common.
pub(super) struct Shared {
    pub modules: Box<dyn Modules>,
    /// As in [`Domain::ALL`].
    pub inboxes: Vec<Inbox>,
    pub notices: Arc<Line<Notice>>,
    pub requests: Arc<Line<UiRequest>>,
    pub bus: Bus,
    pub tasks: Tasks,
    states: Mutex<BTreeMap<TypeId, Thing>>,
    /// The modules that broke.
    pub off: Mutex<BTreeSet<Part>>,
    /// Those of the engine itself. The platform has more.
    pub warnings: Mutex<Vec<SystemWarning>>,
    /// Every `start` has been called.
    pub started: watch::Sender<bool>,
    /// This module and all after it shall stop.
    pub stopping: watch::Sender<Option<Part>>,
    /// How many still bring something back from last time.
    pub holds: watch::Sender<u32>,
}

impl Shared {
    pub fn new(modules: impl Modules) -> Self {
        Self {
            modules: Box::new(modules),
            inboxes: Domain::ALL.iter().map(|_| Inbox::default()).collect(),
            notices: Arc::default(),
            requests: Arc::default(),
            bus: Bus::default(),
            tasks: Tasks::default(),
            states: Mutex::default(),
            off: Mutex::default(),
            warnings: Mutex::default(),
            started: watch::Sender::default(),
            stopping: watch::Sender::default(),
            holds: watch::Sender::default(),
        }
    }

    pub fn inbox(&self, domain: Domain) -> &Inbox {
        &self.inboxes[domain as usize]
    }

    /// Ends everything at once and for good. A state may hold an [`EngineCx`], so without this the engine would keep
    /// itself alive.
    pub fn end(&self) {
        self.inboxes.iter().for_each(Inbox::close);
        self.tasks.close();
        let states = std::mem::take(&mut *lock(&self.states));
        drop(states); // outside the lock: one of them may look for another
    }
}
