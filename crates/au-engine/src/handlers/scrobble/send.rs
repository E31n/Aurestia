//! Sends what waits in the outbox to ListenBrainz, Last.fm and servers.

use std::sync::Arc;

use au_contracts::engine::{LoginService, SettingsSlice};
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::UnixMs;
use au_contracts::provider::{Capabilities, PlaybackReport, Providers, ReportState};
use au_scrobble::{
    LASTFM_BATCH, LASTFM_LANE, LISTENBRAINZ_BATCH, LISTENBRAINZ_LANE, LastFm, ListenBrainz, Pending, Play, Queue,
    SERVER_LANE,
};
use au_store::outbox::{FailOutcome, retry_at};
use tokio::sync::watch;

use super::keys;
use super::login;
use super::state::State;
use crate::spine::{EngineCx, notice};

const IDLE_WAIT_MS: u64 = 60_000;
const SERVER_BATCH: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Service {
    ListenBrainz,
    LastFm,
}

impl Service {
    fn login(self) -> LoginService {
        match self {
            Self::ListenBrainz => LoginService::ListenBrainz,
            Self::LastFm => LoginService::LastFm,
        }
    }

    fn lane(self) -> &'static str {
        match self {
            Self::ListenBrainz => LISTENBRAINZ_LANE,
            Self::LastFm => LASTFM_LANE,
        }
    }

    fn batch(self) -> u32 {
        match self {
            Self::ListenBrainz => LISTENBRAINZ_BATCH,
            Self::LastFm => LASTFM_BATCH,
        }
    }

    fn enabled(self, settings: &SettingsSlice) -> bool {
        match self {
            Self::ListenBrainz => settings.scrobble_listenbrainz(),
            Self::LastFm => settings.scrobble_lastfm(),
        }
    }
}

pub(super) async fn listenbrainz(cx: EngineCx, state: Arc<State>, queue: Queue) {
    service(cx, state, queue, Service::ListenBrainz).await;
}

pub(super) async fn lastfm(cx: EngineCx, state: Arc<State>, queue: Queue) {
    service(cx, state, queue, Service::LastFm).await;
}

async fn service(cx: EngineCx, state: Arc<State>, queue: Queue, target: Service) {
    let login_service = target.login();
    let batch = target.batch();
    let mut wake = state.watch();
    let mut settings = cx.slices.settings.watch();
    loop {
        let _ = wake.borrow_and_update();
        let _ = settings.borrow_and_update();
        let current = cx.slices.settings.get();
        let ready = !current.privacy_offline_only()
            && target.enabled(&current)
            && !state.is_paused(login_service)
            && state.account(login_service).is_some()
            && (target != Service::LastFm || keys::of(&cx).get().is_some());
        if !ready {
            if rest(&cx, &mut wake, &mut settings, None).await {
                break;
            }
            continue;
        }
        let Some(account) = state.account(login_service) else {
            continue;
        };
        let net = match cx.net() {
            Ok(net) => net.clone(),
            Err(_) => {
                if rest(&cx, &mut wake, &mut settings, Some(30_000)).await {
                    break;
                }
                continue;
            }
        };
        let now = cx.rt.unix_ms();
        let lane = super::account_lane(target.lane(), &account);
        let due = match queue.due_plays(&lane, now, batch).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!(code = ?error.code, "the scrobble outbox could not be read");
                if rest(&cx, &mut wake, &mut settings, Some(5_000)).await {
                    break;
                }
                continue;
            }
        };
        if due.is_empty() {
            let wait = match queue.next_due_ms(&lane, now, IDLE_WAIT_MS).await {
                Ok(wait) => wait,
                Err(error) => {
                    tracing::warn!(code = ?error.code, "the scrobble outbox could not be read");
                    Some(5_000)
                }
            };
            if rest(&cx, &mut wake, &mut settings, wait).await {
                break;
            }
            continue;
        }
        let current = || {
            state
                .account(login_service)
                .is_some_and(|a| a.name() == account.name() && a.secret() == account.secret())
        };
        if state.is_paused(login_service) || !current() || !target.enabled(&cx.slices.settings.get()) {
            continue;
        }
        let plays: Vec<Play> = due.iter().map(|entry| entry.payload.clone()).collect();
        let result = match target {
            Service::ListenBrainz => ListenBrainz::new(net).submit(account.secret(), &plays).await,
            Service::LastFm => match keys::of(&cx).get() {
                Some(app) => LastFm::new(app, net).scrobble(account.secret(), &plays).await,
                None => Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "Last.fm is not configured in this build",
                )),
            },
        };
        match result {
            Ok(()) => {
                for entry in &due {
                    if let Err(error) = queue.succeed(entry.id).await {
                        tracing::warn!(code = ?error.code, "a sent scrobble could not be removed from the outbox");
                    }
                }
            }
            // A late rejection must not sign out a replacement session.
            Err(error) if current() => {
                failed(&cx, &state, &queue, target, &due, error).await;
            }
            Err(_) => {}
        }
    }
}

async fn failed(
    cx: &EngineCx,
    state: &State,
    queue: &Queue,
    target: Service,
    pending: &[Pending<Play>],
    error: CoreError,
) {
    let login_service = target.login();
    let offline_only = cx.slices.settings.get().privacy_offline_only();
    match outcome(&error, login_service, offline_only) {
        Outcome::Pause => login::refused(cx, state, login_service, error).await,
        Outcome::Drop => {
            tracing::warn!(service = login::label(login_service), code = ?error.code, "a scrobble was refused");
            for entry in pending {
                if let Err(problem) = queue.succeed(entry.id).await {
                    tracing::warn!(code = ?problem.code, "a refused scrobble could not be removed from the outbox");
                }
            }
        }
        Outcome::Retry => {
            tracing::debug!(
                service = login::label(login_service),
                code = ?error.code,
                "scrobbles wait for another try"
            );
            let now = cx.rt.unix_ms();
            for entry in pending {
                let retry = next_attempt(now, entry.attempts, &error);
                match queue.fail(entry.id, retry).await {
                    Ok(FailOutcome::Dropped(_)) => dropped_notice(cx, login::label(login_service)),
                    Ok(_) => {}
                    Err(problem) => {
                        tracing::warn!(code = ?problem.code, "a scrobble failure could not be recorded")
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// The login no longer works: wait for a new one.
    Pause,
    /// Wait and try again.
    Retry,
    /// The service will never take this play.
    Drop,
}

fn outcome(error: &CoreError, service: LoginService, offline_only: bool) -> Outcome {
    match &error.code {
        ErrorCode::Unauthorized => Outcome::Pause,
        // Last.fm answers an invalid API key or signature with a refused request; with offline-only off that needs a
        // new login rather than more attempts.
        ErrorCode::PermissionDenied if service == LoginService::LastFm && !offline_only => Outcome::Pause,
        ErrorCode::PermissionDenied
        | ErrorCode::Offline
        | ErrorCode::Timeout
        | ErrorCode::RateLimited { .. }
        | ErrorCode::Conflict
        | ErrorCode::Internal
        | ErrorCode::Cancelled
        | ErrorCode::DeviceUnavailable => Outcome::Retry,
        _ => Outcome::Drop,
    }
}

pub(super) async fn server(cx: EngineCx, state: Arc<State>, queue: Queue) {
    let mut wake = state.watch();
    let mut settings = cx.slices.settings.watch();
    loop {
        let _ = wake.borrow_and_update();
        let _ = settings.borrow_and_update();
        let now = cx.rt.unix_ms();
        let due = match queue.due_servers(now, SERVER_BATCH).await {
            Ok(due) => due,
            Err(error) => {
                tracing::warn!(code = ?error.code, "the server scrobble outbox could not be read");
                if rest(&cx, &mut wake, &mut settings, Some(5_000)).await {
                    break;
                }
                continue;
            }
        };
        if due.is_empty() {
            let wait = match queue.next_due_ms(SERVER_LANE, now, IDLE_WAIT_MS).await {
                Ok(wait) => wait,
                Err(error) => {
                    tracing::warn!(code = ?error.code, "the server scrobble outbox could not be read");
                    Some(5_000)
                }
            };
            if rest(&cx, &mut wake, &mut settings, wait).await {
                break;
            }
            continue;
        }
        for entry in &due {
            send_server(&cx, &queue, entry).await;
        }
    }
}

async fn send_server(cx: &EngineCx, queue: &Queue, entry: &Pending<au_scrobble::ServerPlay>) {
    let play = &entry.payload;
    let provider = cx.providers.get(play.source);
    if provider
        .as_ref()
        .is_some_and(|p| !p.capabilities().contains(Capabilities::REPORT))
    {
        let _ = queue.succeed(entry.id).await;
        return;
    }
    let report = PlaybackReport {
        item: play.item.clone(),
        state: ReportState::Scrobble,
        position_ms: play.heard_ms,
        started_at: play.started_at,
        rate: 1.0,
    };
    let answer = match &provider {
        Some(provider) => provider.report(&report).await,
        // Switched off, or not restored yet after a start. The play waits for it.
        None => Err(CoreError::new(ErrorCode::Offline, "the source is not there").from_source(play.source)),
    };
    match answer {
        Ok(()) => {
            if let Err(error) = queue.succeed(entry.id).await {
                tracing::warn!(code = ?error.code, "a server scrobble could not be removed from the outbox");
            }
        }
        Err(error) if matches!(&error.code, ErrorCode::Unsupported | ErrorCode::NotFound) => {
            let _ = queue.succeed(entry.id).await;
        }
        Err(error) => {
            let retry = next_attempt(cx.rt.unix_ms(), entry.attempts, &error);
            match queue.fail(entry.id, retry).await {
                Ok(FailOutcome::Dropped(_)) => dropped_notice(cx, "the server"),
                Ok(_) => {}
                Err(problem) => {
                    tracing::warn!(code = ?problem.code, cause = ?error.code, "a server scrobble failure could not be recorded")
                }
            }
        }
    }
}

/// Count from the reply, even when the request itself took longer than the backoff.
fn next_attempt(now: UnixMs, attempts: u32, error: &CoreError) -> UnixMs {
    let retry = retry_at(now, attempts.saturating_add(1));
    match &error.code {
        ErrorCode::RateLimited {
            retry_after_ms: Some(delay),
        } => retry.max(now.saturating_add_unsigned(*delay)),
        _ => retry,
    }
}

fn dropped_notice(cx: &EngineCx, service: &str) {
    let mut alert = notice(au_contracts::engine::NoticeLevel::Warning, "scrobble.dropped");
    alert.args.insert("service".to_owned(), service.to_owned());
    cx.notice(alert);
}

/// Waits for something new to do. `true`: the engine is stopping.
async fn rest(
    cx: &EngineCx,
    wake: &mut watch::Receiver<u64>,
    settings: &mut watch::Receiver<Arc<SettingsSlice>>,
    wait_ms: Option<u64>,
) -> bool {
    let sleep = async {
        match wait_ms {
            Some(ms) => cx.rt.sleep_ms(ms).await,
            None => std::future::pending::<()>().await,
        }
    };
    tokio::select! {
        biased;
        () = cx.stopping() => true,
        _ = wake.changed() => false,
        _ = settings.changed() => false,
        () = sleep => false,
    }
}
