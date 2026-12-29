//! Best-effort status for the current server session. Only completed listens belong in the outbox.
use std::sync::Arc;

use au_contracts::engine::{PlayStatus, PlaybackSlice};
use au_contracts::ids::VersionId;
use au_contracts::platform::Network;
use au_contracts::provider::{Capabilities, MediaProvider, PlaybackReport, Providers, ReportState};

use crate::spine::EngineCx;

const INTERVAL_MS: u64 = 15_000;

struct Session {
    play: u64,
    version: VersionId,
    provider: Arc<dyn MediaProvider>,
    report: PlaybackReport,
    next: u64,
    seek: u64,
}

fn allowed(cx: &EngineCx) -> bool {
    let s = cx.slices.settings.get();
    s.server_status() && !s.privacy_offline_only() && cx.slices.system.get().network != Network::Offline
}

impl Session {
    fn start(cx: &EngineCx, p: &PlaybackSlice, now: u64) -> Option<Self> {
        if p.status != PlayStatus::Playing {
            return None;
        }
        let version = p.version?;
        let v = p.track.as_ref()?.versions.iter().find(|v| v.id == version)?;
        let provider = cx.providers.get(v.source)?;
        if !provider.capabilities().contains(Capabilities::REPORT) {
            return None;
        }
        Some(Self {
            play: p.play,
            version,
            provider,
            next: now.saturating_add(INTERVAL_MS),
            seek: p.seek_sequence,
            report: PlaybackReport {
                item: v.item.clone(),
                started_at: cx.rt.unix_ms(),
                position_ms: p.position_at(now),
                rate: p.dsp.speed,
                state: ReportState::Started,
            },
        })
    }

    fn update(&mut self, p: &PlaybackSlice, now: u64) -> bool {
        let paused = p.status != PlayStatus::Playing;
        let changed = (self.report.state == ReportState::Paused) != paused
            || p.seek_sequence != self.seek
            || p.dsp.speed != self.report.rate;
        self.report.position_ms = p.position_at(now);
        if !changed && (paused || now < self.next) {
            return false;
        }
        self.seek = p.seek_sequence;
        self.report.rate = p.dsp.speed;
        self.report.state = if paused {
            ReportState::Paused
        } else {
            ReportState::Progress
        };
        self.next = now.saturating_add(INTERVAL_MS);
        true
    }

    async fn send(&self, cx: &EngineCx) {
        let mut settings = cx.slices.settings.watch();
        let mut system = cx.slices.system.watch();
        let id = self.provider.source();
        // Managed sources signal removal before closing the provider. A directly
        // injected provider may have no scan worker.
        let mut source = cx.source_work(id).ok();
        let request = self.provider.report(&self.report);
        tokio::pin!(request);
        loop {
            if !allowed(cx) || !cx.providers.get(id).is_some_and(|p| Arc::ptr_eq(&p, &self.provider)) {
                return;
            }
            tokio::select! {
                biased;
                () = cx.stopping() => return,
                () = async {
                    match source.as_mut() {
                        Some(stop) => { let _ = stop.changed().await; }
                        None => std::future::pending().await,
                    }
                } => return,
                changed = settings.changed() => if changed.is_err() {return},
                changed = system.changed() => if changed.is_err() {return},
                _ = &mut request => return,
            }
        }
    }
}

// The playback watch coalesces ticks during slow requests. Re-read it after sending a stop,
// so a slow server cannot start a track that has already been skipped.
pub(super) async fn run(cx: EngineCx) {
    let mut playback = cx.slices.playback.watch();
    let mut settings = cx.slices.settings.watch();
    let mut system = cx.slices.system.watch();
    let mut active: Option<Session> = None;
    loop {
        let p = playback.borrow_and_update().clone();
        let now = cx.rt.mono_ms();
        if !allowed(&cx) {
            active = None;
        } else if let Some(session) = active.as_mut() {
            if p.play != session.play
                || p.version != Some(session.version)
                || matches!(p.status, PlayStatus::Idle | PlayStatus::Failed)
            {
                if p.play == session.play && p.version == Some(session.version) {
                    session.report.position_ms = p.position_ms;
                }
                session.report.state = ReportState::Stopped;
                session.send(&cx).await;
                active = None;
                continue;
            }
            if session.update(&p, now) {
                session.send(&cx).await;
            }
        } else if let Some(session) = Session::start(&cx, &p, now) {
            session.send(&cx).await;
            active = Some(session);
        }
        let due = active
            .as_ref()
            .filter(|s| s.report.state != ReportState::Paused)
            .map(|s| s.next.saturating_sub(cx.rt.mono_ms()));
        tokio::select! {
            () = cx.stopping() => return,
            result = playback.changed() => if result.is_err() {return},
            result = settings.changed() => if result.is_err() {return},
            result = system.changed() => if result.is_err() {return},
            () = async { if let Some(ms) = due { cx.rt.sleep_ms(ms).await } else { std::future::pending().await } } => {}
        }
    }
}
