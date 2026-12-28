//! Running the modules, each so that its panic stays its own.

use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use au_contracts::engine::{Intent, NoticeLevel, Query, QueryResult, SystemWarning};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::rt::{BoxFut, MaybeSend, TaskHandle};
use tokio::sync::oneshot;

use super::cx::{EngineCx, Shared};
use super::log::Kind;
use super::part::{Domain, Part};
use super::tasks::{Broke, Owner, caught};
use super::{lock, notice, table, until};

impl EngineCx {
    /// Runs something in the background until it ends, its handle is dropped, or the engine stops. A panic switches
    /// this module off.
    ///
    /// What `start` spawns are listeners. They begin once every module has been started. When the engine stops, it
    /// waits for them, so they have to notice: see [`stopping`](Self::stopping). It waits for nothing else.
    #[must_use = "dropping the handle stops the task"]
    pub fn spawn(&self, task: impl Future<Output = ()> + MaybeSend + 'static) -> TaskHandle {
        if self.is_off() {
            return TaskHandle::new(|| ()); // nothing runs, so there is nothing to stop
        }
        let started = *self.shared.started.borrow();
        let owner = if started {
            Owner::Worker(self.part)
        } else {
            Owner::Listener(self.part)
        };
        self.run(owner, self.part.name(), task)
    }

    /// Register a platform listener after construction. Shutdown waits for it
    /// alongside the listeners started by the module itself.
    pub(crate) fn spawn_listener(&self, task: impl Future<Output = ()> + MaybeSend + 'static) -> TaskHandle {
        self.run(Owner::Listener(self.part), self.part.name(), task)
    }

    fn run(
        &self,
        owner: Owner,
        name: &'static str,
        task: impl Future<Output = ()> + MaybeSend + 'static,
    ) -> TaskHandle {
        let Some(id) = self.shared.tasks.enter(owner) else {
            return TaskHandle::new(|| ()); // the engine has stopped
        };
        let cx = self.clone();
        let running = async move {
            until(cx.shared.started.subscribe(), |started| *started).await;
            if let Err(Broke) = caught(task).await {
                cx.broke();
            }
            // Release the listener's database and other resources before
            // waking shutdown. A different thread can immediately reopen it.
            let shared = cx.shared.clone();
            drop(cx);
            shared.tasks.leave(id);
        };
        self.shared.tasks.keep(id, self.rt.spawn(name, Box::pin(running)));
        let shared = Arc::downgrade(&self.shared);
        TaskHandle::new(move || {
            if let Some(shared) = shared.upgrade() {
                shared.tasks.stop(id);
            }
        })
    }

    /// Ready when the engine wants this module to stop. A listener then writes what is not saved yet and returns, best
    /// within half a second: after that the next one stops too. What [`listen`](Self::listen) gave ends by itself.
    pub async fn stopping(&self) {
        let stopping = self.shared.stopping.subscribe();
        until(stopping, |from| from.is_some_and(|from| self.part >= from)).await;
    }

    /// For the `start` of a module that brings something back from last time. Until this is dropped,
    /// [`Engine::ready`](super::Engine::ready) lets the screens wait, at most two seconds.
    pub fn hold(&self) -> Hold {
        self.shared.holds.send_modify(|holds| *holds += 1);
        Hold(self.shared.clone())
    }

    /// Unlike the first screen, automatic playback must wait for sources and
    /// privacy settings even when startup takes longer than two seconds.
    pub(crate) async fn startup_complete(&self) {
        until(self.shared.holds.subscribe(), |holds| *holds == 0).await;
    }

    /// Carries out what a domain is asked for, one by one.
    pub(super) fn serve(&self, domain: Domain) {
        let cx = self.clone();
        let service = async move {
            while let Some((part, intent)) = cx.shared.inbox(domain).next().await {
                cx.of(part).carry_out(intent).await;
            }
        };
        self.run(Owner::Domain, domain.name(), service).detach();
    }

    async fn carry_out(&self, intent: Intent) {
        tracing::debug!(part = self.part.name(), intent = %Kind(&intent), "carries out");
        let work = async { self.shared.modules.handle(self.clone(), intent).await };
        match self.guarded(work).await {
            Some(Ok(())) => {}
            Some(Err(error)) => self.report(&error),
            None => {
                let mut notice = notice(NoticeLevel::Error, "spine.part-failed");
                notice.args.insert("part".into(), self.part.name().into());
                self.notice(notice);
            }
        }
    }

    /// Answers as [`EngineApi::query`](au_contracts::engine::EngineApi::query) does: dropping the future stops the
    /// work.
    pub fn query(&self, query: Query) -> BoxFut<'static, Result<QueryResult, CoreError>> {
        let elsewhere = matches!(query, Query::Queue { .. }) && self.controls_another();
        let part = if elsewhere {
            Part::Connect
        } else {
            table::answerer(&query)
        };
        let cx = self.of(part);
        let asked = cx.clone();
        let (to, answer) = oneshot::channel();
        // In a task of its own: whoever waits may be a screen, and that is no place for work.
        let task = cx.run(Owner::Worker(part), part.name(), async move {
            let work = async { asked.shared.modules.answer(asked.clone(), query).await };
            let answer = asked.answered(work).await;
            let _ = to.send(answer); // nobody waits any more
        });
        Box::pin(async move {
            let _task = task;
            let stopped = |_| Err(CoreError::new(ErrorCode::Cancelled, "the engine has stopped"));
            answer.await.unwrap_or_else(stopped)
        })
    }

    /// Calls the `start` of this module.
    pub(super) fn start(&self) {
        match catch_unwind(AssertUnwindSafe(|| self.shared.modules.start(self))) {
            Ok(Some(listener)) => self.keep(listener),
            Ok(None) => {}
            Err(_) => self.broke(),
        }
    }

    /// Holds a handle for as long as this module runs.
    fn keep(&self, handle: TaskHandle) {
        let tasks = &self.shared.tasks;
        if let Some(id) = tasks.enter(Owner::Worker(self.part)) {
            tasks.keep(id, handle);
        }
    }

    /// Runs some work of this module. `None`: it is off, or it broke over this.
    pub(super) async fn guarded<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        if self.is_off() {
            return None;
        }
        match caught(work).await {
            Ok(done) => Some(done),
            Err(Broke) => {
                self.broke();
                None
            }
        }
    }

    /// The same for work that can fail anyway.
    pub(super) async fn answered<T>(&self, work: impl Future<Output = Result<T, CoreError>>) -> Result<T, CoreError> {
        let off = || CoreError::new(ErrorCode::Internal, format!("the part `{}` is off", self.part.name()));
        self.guarded(work).await.unwrap_or_else(|| Err(off()))
    }

    pub(super) fn is_off(&self) -> bool {
        lock(&self.shared.off).contains(&self.part)
    }

    /// Nobody knows what a module that panicked had in its hands. So it stays off until the app starts again.
    fn broke(&self) {
        if !lock(&self.shared.off).insert(self.part) {
            return;
        }
        tracing::error!(part = self.part.name(), "broke and stays off");
        self.shared.bus.close(self.part);
        self.shared.tasks.stop_part(self.part);
        self.warn(SystemWarning::PartFailed {
            name: self.part.name().into(),
        });
    }
}

/// See [`EngineCx::hold`].
pub struct Hold(Arc<Shared>);

impl Drop for Hold {
    fn drop(&mut self) {
        self.0.holds.send_modify(|holds| *holds -= 1);
    }
}
