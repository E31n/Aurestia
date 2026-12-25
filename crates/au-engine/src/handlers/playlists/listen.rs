//! A finished scan brings the source's playlists; a network that comes back and the clock send changes that wait.

use std::future::pending;
use std::pin::pin;

use au_contracts::ids::SourceId;
use au_contracts::platform::Network;
use au_library::playlist_sync::PlaylistSync;
use au_store::playlists::PlaylistRepo;
use tokio::sync::{mpsc::UnboundedReceiver, watch};

use super::{bump, syncer, tell_report};
use crate::spine::{EngineCx, Event};

/// How often changes that still wait for a server are tried again.
const RETRY_EVERY_MS: u64 = 30_000;

enum Wake {
    Stop,
    Event(Option<Event>),
    Online(Network),
    Due,
}

pub(super) async fn run(cx: EngineCx, mut events: UnboundedReceiver<Event>) {
    let Ok(sync) = syncer(&cx) else {
        return;
    };
    let mut network = cx.platform.network();
    let mut stopping = pin!(cx.stopping());
    let mut due = cx.rt.sleep_ms(RETRY_EVERY_MS);
    loop {
        let wake = tokio::select! {
            biased;
            () = &mut stopping => Wake::Stop,
            event = events.recv() => Wake::Event(event),
            network = watch_news(&mut network) => Wake::Online(network),
            () = due.as_mut() => Wake::Due,
        };
        match wake {
            Wake::Stop => break,
            Wake::Event(None) => break,
            Wake::Event(Some(Event::ScanFinished { source })) => pull(&cx, &sync, source).await,
            Wake::Event(Some(_)) => {}
            Wake::Online(network) if network != Network::Offline => flush(&cx, &sync).await,
            Wake::Online(_) => {}
            Wake::Due => {
                flush(&cx, &sync).await;
                due = cx.rt.sleep_ms(RETRY_EVERY_MS);
            }
        }
    }
}

/// Never comes back when nobody is there who could send anything.
async fn watch_news(network: &mut watch::Receiver<Network>) -> Network {
    if network.changed().await.is_err() {
        pending::<()>().await;
    }
    *network.borrow_and_update()
}

async fn pull(cx: &EngineCx, sync: &PlaylistSync, source: SourceId) {
    match sync.pull(source).await {
        Ok(report) => {
            tell_report(cx, &report);
            bump(cx);
        }
        Err(error) => {
            tracing::warn!(
                code = ?error.code,
                source = source.0,
                "the playlists of a source could not be read: {}",
                error.message
            );
        }
    }
}

/// The lists are only read again when one of them changed: this runs all day, also while a server is away.
async fn flush(cx: &EngineCx, sync: &PlaylistSync) {
    let Ok(db) = cx.db() else { return };
    let repo = PlaylistRepo::new(db.clone());
    let before = repo.list().await.ok();
    match sync.flush().await {
        Ok(report) => tell_report(cx, &report),
        Err(error) => {
            tracing::warn!(
                code = ?error.code,
                "waiting playlist changes could not be sent: {}",
                error.message
            );
        }
    }
    if before != repo.list().await.ok() {
        bump(cx);
    }
}
