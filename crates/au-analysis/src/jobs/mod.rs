//! Background analysis of one library snapshot. Run again after a scan or download.

mod measure;

use std::collections::VecDeque;
use std::future::pending;
use std::sync::Arc;

use au_audio::decode::{ByteSource, is_not_yet};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::TrackId;
use au_contracts::model::AudioFormat;
use au_contracts::rt::{BoxFut, MaybeSend, MaybeSync, Runtime, TaskHandle};
use au_store::db::Db;
use au_store::media::{MediaRepo, TrackAnalysis};
use tokio::sync::{mpsc, oneshot, watch};

/// Change this when any stored measurement or its encoding changes.
pub const ALGO_VERSION: u32 = 2;

pub type Input = (Box<dyn ByteSource>, AudioFormat);

/// The caller owns playback and power policy. One worker is paced for
/// playback. Two workers can run at full speed on an idle machine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    pub allowed: bool,
    pub threads: u8,
}

impl Budget {
    fn permits(self, slot: usize) -> bool {
        self.allowed && slot < usize::from(self.threads.clamp(1, 2))
    }
}

/// Measure one local file without storing it. Dropping the future stops the measurement.
pub async fn measure_one(
    track: TrackId,
    (source, format): Input,
    rt: &dyn Runtime,
) -> Result<TrackAnalysis, CoreError> {
    if source.is_live() {
        return Err(CoreError::new(ErrorCode::Unsupported, "analysis needs a local file"));
    }
    let (_sender, budget) = watch::channel(Budget {
        allowed: true,
        threads: 1,
    });
    match measure::song(track, source, format, rt, &budget, 0).await? {
        Outcome::Save(row) => Ok(row),
        _ => Err(CoreError::new(ErrorCode::Cancelled, "analysis stopped")),
    }
}

/// Dropping the handle cancels the pass, including its in-flight songs.
pub struct Analyzer {
    _task: TaskHandle,
    done: mpsc::Receiver<Result<TrackId, CoreError>>,
}

impl Analyzer {
    /// `open` may only return local or already cached bytes. Return `None` if
    /// those bytes have gone away since the queue was read.
    pub fn run<F>(db: Db, open: F, rt: Arc<dyn Runtime>, budget: watch::Receiver<Budget>) -> Self
    where
        F: Fn(TrackId) -> BoxFut<'static, Option<Input>> + MaybeSend + MaybeSync + 'static,
    {
        let (send, done) = mpsc::channel(32);
        let pass = Pass {
            repo: MediaRepo::new(db),
            open: Arc::new(open),
            rt: rt.clone(),
            budget,
        };
        let task = rt.spawn(
            "analysis",
            Box::pin(async move {
                if let Err(error) = pass.run(&send).await {
                    let _ = send.send(Err(error)).await;
                }
            }),
        );
        Self { _task: task, done }
    }

    /// One notification per committed result, including unreadable files.
    /// `None` ends the pass. Deferred tracks stay eligible for the next pass.
    pub async fn next(&mut self) -> Result<Option<TrackId>, CoreError> {
        self.done.recv().await.transpose()
    }
}

struct Pass<F> {
    repo: MediaRepo,
    open: Arc<F>,
    rt: Arc<dyn Runtime>,
    budget: watch::Receiver<Budget>,
}

enum Outcome {
    Deferred,
    Interrupted,
    Save(TrackAnalysis),
}

type Job = BoxFut<'static, Result<(TrackId, Outcome), CoreError>>;

async fn completed(slot: &mut Option<Job>) -> Result<(TrackId, Outcome), CoreError> {
    let Some(job) = slot else { return pending().await };
    let result = job.await;
    *slot = None;
    result
}

impl<F> Pass<F>
where
    F: Fn(TrackId) -> BoxFut<'static, Option<Input>> + MaybeSend + MaybeSync + 'static,
{
    async fn run(mut self, done: &mpsc::Sender<Result<TrackId, CoreError>>) -> Result<(), CoreError> {
        let mut queue = VecDeque::from(self.repo.analysis_queue(ALGO_VERSION).await?);
        let mut first = None;
        let mut second = None;
        while !queue.is_empty() || first.is_some() || second.is_some() {
            if self.budget.is_closed() {
                break;
            }
            let budget = *self.budget.borrow_and_update();
            for (index, slot) in [&mut first, &mut second].into_iter().enumerate() {
                if slot.is_none()
                    && budget.permits(index)
                    && let Some(track) = queue.pop_front()
                {
                    *slot = Some(self.start(index, track));
                }
            }
            let result = tokio::select! {
                biased;
                change = self.budget.changed() => {
                    if change.is_err() { break; }
                    continue;
                }
                result = completed(&mut first) => result,
                result = completed(&mut second) => result,
            };
            let (track, outcome) = match result {
                Ok(result) => result,
                Err(error) => {
                    tracing::debug!(code = ?error.code, "analysis worker failed");
                    continue;
                }
            };
            match outcome {
                Outcome::Deferred => {}
                Outcome::Interrupted => queue.push_front(track),
                Outcome::Save(row) => {
                    match self.repo.save_analysis(row).await {
                        Ok(()) => {}
                        Err(error) if error.code == ErrorCode::NotFound => continue, // removed during decoding
                        Err(error) => {
                            tracing::debug!(code = ?error.code, "could not save analysis");
                            continue;
                        }
                    }
                    if done.send(Ok(track)).await.is_err() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    fn start(&self, slot: usize, track: TrackId) -> Job {
        let open = self.open.clone();
        let rt = self.rt.clone();
        let budget = self.budget.clone();
        let (send, recv) = oneshot::channel();
        let task = self.rt.spawn(
            "analyse song",
            Box::pin(async move {
                let outcome = if !budget.borrow().permits(slot) {
                    Outcome::Interrupted
                } else if let Some((source, format)) = open(track).await {
                    if source.is_live() {
                        Outcome::Deferred
                    } else {
                        match measure::song(track, source, format, rt.as_ref(), &budget, slot).await {
                            Ok(result) => result,
                            Err(error)
                                if error.retryable
                                    || is_not_yet(&error)
                                    || matches!(
                                        error.code,
                                        ErrorCode::NotFound
                                            | ErrorCode::PermissionDenied
                                            | ErrorCode::DeviceUnavailable
                                            | ErrorCode::Cancelled
                                    ) =>
                            {
                                tracing::debug!(code = ?error.code, "analysis deferred");
                                Outcome::Deferred
                            }
                            Err(error) => {
                                tracing::debug!(code = ?error.code, "unreadable song");
                                Outcome::Save(measure::empty(track, rt.unix_ms()))
                            }
                        }
                    }
                } else {
                    Outcome::Deferred
                };
                let _ = send.send((track, outcome));
            }),
        );
        Box::pin(async move {
            let _task = task;
            recv.await
                .map_err(|_| CoreError::new(ErrorCode::Internal, "analysis worker stopped"))
        })
    }
}
