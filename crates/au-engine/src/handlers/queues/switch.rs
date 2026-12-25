//! A handoff freezes the old clock before saving, then restores the new one through the ordinary player.

use au_contracts::audio::DspSettings;
use au_contracts::engine::{QueueIntent, RepeatMode, ShuffleMode};
use au_contracts::error::CoreError;
use au_contracts::ids::QueueId;
use au_store::queues::{QueueRepo, QueueResume};

use super::{Shared, empty, missing};
use crate::handlers::playback::{self, Saved};
use crate::session::Keeping;
use crate::spine::{EngineCx, unfilled};

/// The backend renders a 30 ms fade on pause. Stopping or loading earlier cuts it short.
const FADE_MS: u64 = 30;

pub(super) async fn apply(cx: &EngineCx, intent: QueueIntent, keeping: &mut Keeping) -> Result<(), CoreError> {
    let state = cx.state::<Shared>();
    let repo = QueueRepo::new(cx.db()?.clone());
    let active = state.lock()?.active();
    match intent {
        QueueIntent::Switch { queue } if queue == active => {}
        QueueIntent::Switch { queue } => {
            switch(cx, &state, &repo, Destination::Existing(queue), keeping).await?;
        }
        QueueIntent::Create { name, icon } => {
            switch(cx, &state, &repo, Destination::New { name, icon }, keeping).await?;
        }
        QueueIntent::Rename { queue, name } => {
            repo.rename(queue, name.clone(), cx.rt.unix_ms()).await?;
            state.lock()?.rename(queue, name)?;
        }
        QueueIntent::Delete { queue } => {
            let replacement = state.lock()?.replacement(queue)?;
            if replacement != active {
                switch(cx, &state, &repo, Destination::Existing(replacement), keeping).await?;
            }
            repo.delete(queue).await?;
            state.lock()?.delete(queue)?;
        }
        _ => return unfilled(),
    }
    Ok(())
}

enum Destination {
    Existing(QueueId),
    New { name: String, icon: String },
}

async fn switch(
    cx: &EngineCx,
    state: &Shared,
    repo: &QueueRepo,
    destination: Destination,
    keeping: &mut Keeping,
) -> Result<(), CoreError> {
    // Validate before disturbing the song. A deleted tab can still have a press on its way.
    if let Destination::Existing(id) = &destination {
        state.lock()?.get(*id)?.saved.as_ref().ok_or_else(missing)?;
    }
    let plays = playback::park(cx).await?;
    let old = playback::saved(cx);
    let revision = playback::queue_page(cx, 0, 0).revision;
    let fade = cx.rt.mono_ms() + if plays { FADE_MS } else { 0 };
    let result = prepare(cx, state, repo, destination, keeping, &old, revision).await;
    let left = fade.saturating_sub(cx.rt.mono_ms());
    if left > 0 {
        cx.rt.sleep_ms(left).await;
    }
    let (mut next, seed) = match result {
        Ok(next) => next,
        Err(error) => {
            playback::bring_back(cx, old, plays).await?;
            return Err(error);
        }
    };
    // Only speed belongs to a queue. Keep the user's present volume, equalizer and other sound settings.
    next.dsp = DspSettings {
        speed: next.dsp.speed,
        ..old.dsp.clone()
    };
    let id = next.queue;
    {
        let mut queues = state.lock()?;
        let (summary, record) = queues.get_mut(old.queue)?;
        summary.count = old.entries.len() as u32;
        summary.position_ms = old.position_ms;
        summary.speed = old.dsp.speed;
        summary.current_title = cx.slices.queue.get().current.as_ref().map(|item| item.title.clone());
        record.saved = Some(old);
        record.revision = revision;
        queues.switch(id)?;
    }
    // Restoring adds exactly one revision. Anything further (for example autoplay) still needs a save.
    keeping.switched(&next, seed, revision + 1);
    playback::bring_back(cx, next, plays).await?;
    state.lock()?.get_mut(id)?.1.saved = None;
    Ok(())
}

async fn prepare(
    cx: &EngineCx,
    state: &Shared,
    repo: &QueueRepo,
    destination: Destination,
    keeping: &Keeping,
    old: &Saved,
    revision: u64,
) -> Result<(Saved, u64), CoreError> {
    keeping.flush_order(cx, old, revision).await?;
    let resume = QueueResume {
        queue: old.queue,
        current: old.current,
        position_ms: old.position_ms,
        speed: old.dsp.speed,
    };
    match destination {
        Destination::Existing(id) => {
            repo.activate(id, resume).await?;
            let queues = state.lock()?;
            let record = queues.get(id)?;
            Ok((record.saved.clone().ok_or_else(missing)?, record.seed))
        }
        Destination::New { name, icon } => {
            let id = repo
                .create_after(name.clone(), icon.clone(), cx.rt.unix_ms(), Some(resume))
                .await?;
            let (summary, record) = empty(id, name, icon);
            state.lock()?.create(summary, record)?;
            let saved = Saved {
                queue: id,
                entries: Vec::new(),
                play_order: Vec::new(),
                current: None,
                position_ms: 0,
                shuffle: ShuffleMode::Off,
                repeat: RepeatMode::Off,
                dsp: DspSettings::default(),
            };
            Ok((saved, 0))
        }
    }
}
