//! Equaliser profiles and sound per device.

mod library;
mod profiles;
mod store;

use std::sync::Arc;

use au_contracts::engine::{EqOrigin, Query, QueryResult, SoundIntent};
use au_contracts::error::CoreError;
use au_contracts::rt::TaskHandle;

pub(crate) use self::profiles::{Profiles, cast};
use crate::handlers::playback;
use crate::spine::{EngineCx, unfilled};

pub(crate) fn start(cx: &EngineCx) -> Option<TaskHandle> {
    let profiles = cx.state::<Profiles>();
    // Starts are synchronous, before any task can run. The first output and early intents wait
    // for restoration. Dropping the task also releases the player if restoration fails.
    let opening = profiles.writing.clone().try_lock_owned().ok()?;
    let hold = cx.hold();
    let mut settings = cx.slices.settings.watch();
    let own = cx.clone();
    Some(cx.spawn(async move {
        let mut book = store::read(&own).await;
        book.publish();
        *profiles.book() = book;
        drop(opening);
        drop(hold);
        loop {
            let stopping = tokio::select! {
                biased;
                () = own.stopping() => true,
                () = profiles.wake.notified() => false,
                Ok(()) = settings.changed() => false,
            };
            let _writer = profiles.writing.lock().await;
            profiles.book().read_quality();
            store::flush(&own, &profiles).await;
            if stopping {
                return;
            }
        }
    }))
}

pub(crate) async fn for_player(cx: &EngineCx) -> Arc<Profiles> {
    let profiles = cx.state::<Profiles>();
    drop(profiles.writing.lock().await);
    profiles
}

pub(crate) async fn handle(cx: &EngineCx, intent: SoundIntent) -> Result<(), CoreError> {
    let profiles = cx.state::<Profiles>();
    let _writer = profiles.writing.lock().await;
    match intent {
        SoundIntent::SaveEq { id, name, curve } => {
            library::save(cx, &profiles, id, name, EqOrigin::User, curve).await?;
        }
        SoundIntent::DeleteEq { id } => library::delete(cx, &profiles, id).await?,
        SoundIntent::ImportEq { name, text } => library::import(cx, &profiles, name, text).await?,
        SoundIntent::UseHeadphones { key } => library::headphones(cx, &profiles, key).await?,
        SoundIntent::SaveDevice { device } => {
            let mut book = profiles.book();
            book.remember(device, &cx.slices);
            // Keep the fallback even if the session is next saved on this output.
            book.pending.default = true;
        }
        SoundIntent::ForgetDevice { device } => {
            store::forget(cx, device.clone()).await?;
            let mut book = profiles.book();
            book.sound.devices.retain(|p| p.device != device);
            book.custom.remove(&device);
            book.show_quality();
        }
        _ => return unfilled(),
    }
    profiles.book().publish();
    playback::refresh_sound(cx)?;
    store::flush(cx, &profiles).await;
    Ok(())
}

pub(crate) async fn answer(cx: &EngineCx, query: Query) -> Result<QueryResult, CoreError> {
    match query {
        Query::Headphones { text, limit } => library::search(cx, &text, limit).await,
        _ => unfilled(),
    }
}
