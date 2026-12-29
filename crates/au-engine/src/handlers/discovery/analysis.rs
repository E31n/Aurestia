//! Background library passes and waveform requests for the current song.

use std::collections::{BTreeSet, VecDeque};
use std::future::pending;
use std::sync::{Mutex, PoisonError};

use au_analysis::jobs::{ALGO_VERSION, Analyzer, Budget, Input, measure_one};
use au_audio::bytes::{ByteOpener, Files, SongCache};
use au_contracts::engine::{DownloadState, DownloadsSlice, PlayStatus, PlaybackSlice};
use au_contracts::error::CoreError;
use au_contracts::ids::{TrackId, VersionId};
use au_contracts::model::{AudioFormat, Availability};
use au_contracts::provider::{Providers, SourceKind, StreamRequest, StreamSource};
use au_contracts::rt::BoxFut;
use au_store::media::MediaRepo;
use tokio::sync::{mpsc, watch};

use crate::spine::{EngineCx, Event};

const START_MS: u64 = 20_000;
const QUIET_MS: u64 = 4_000;
/// Finished streams that wait for their turn. Each holds a file open.
const STREAMS: usize = 4;

pub(super) fn start(cx: &EngineCx) {
    cx.spawn(run(cx.clone(), cx.listen())).detach();
    cx.spawn(streams(cx.clone(), cx.listen())).detach();
}

fn finished(downloads: &DownloadsSlice) -> BTreeSet<VersionId> {
    downloads
        .items
        .iter()
        .filter(|item| item.state == DownloadState::Done)
        .map(|item| item.version)
        .collect()
}

async fn run(cx: EngineCx, mut events: mpsc::UnboundedReceiver<Event>) {
    let Ok(db) = cx.db() else { return };
    let mut settings = cx.slices.settings.watch();
    let mut playback = cx.slices.playback.watch();
    let mut battery = cx.platform.battery();
    let mut library = cx.slices.library.watch();
    let mut previous = library.borrow_and_update().clone();
    let mut downloads = cx.slices.downloads.watch();
    let mut done = finished(&downloads.borrow_and_update());
    let mut enabled = settings.borrow_and_update().library_analysis();
    let mut due = enabled.then(|| cx.rt.mono_ms().saturating_add(START_MS));
    let budget = watch::Sender::new(Budget {
        allowed: false,
        threads: 1,
    });
    let mut pass: Option<Analyzer> = None;
    let mut last = None;

    loop {
        let playing = playback.borrow_and_update().status == PlayStatus::Playing;
        let allowed = enabled && battery.borrow_and_update().is_none_or(|b| b.charging || b.percent > 40);
        let next = Budget {
            allowed,
            threads: if playing { 1 } else { 2 },
        };
        if *budget.borrow() != next {
            budget.send_replace(next);
        }
        let now = cx.rt.mono_ms();
        let wait = due.map(|at| at.saturating_sub(now));
        tokio::select! {
            biased;
            () = cx.stopping() => return,
            Ok(()) = settings.changed() => {
                let on = settings.borrow_and_update().library_analysis();
                if enabled != on {
                    enabled = on;
                    due = on.then(|| cx.rt.mono_ms());
                    if !on {
                        budget.send_replace(Budget { allowed: false, threads: 1 });
                        pass = None;
                        publish(&cx, &mut last);
                    }
                }
            }
            Ok(()) = battery.changed() => {}
            Ok(()) = playback.changed() => {}
            Some(event) = events.recv() => {
                if enabled && matches!(event, Event::ScanFinished { .. }) {
                    due = Some(cx.rt.mono_ms().saturating_add(QUIET_MS));
                }
            }
            Ok(()) = downloads.changed() => {
                let current = finished(&downloads.borrow_and_update());
                if enabled && !current.is_subset(&done) {
                    due = Some(cx.rt.mono_ms().saturating_add(QUIET_MS));
                }
                done = current;
            }
            Ok(()) = library.changed() => {
                let current = library.borrow_and_update().clone();
                // A pass itself changes the analysed count.
                if enabled && previous.revision != current.revision
                    && (previous.analysed == current.analysed || previous.tracks != current.tracks)
                {
                    due = Some(cx.rt.mono_ms().saturating_add(QUIET_MS));
                }
                previous = current;
            }
            result = async {
                match &mut pass {
                    Some(job) => job.next().await,
                    None => pending().await,
                }
            } => match result {
                Ok(Some(track)) => last = Some(track),
                Ok(None) => {
                    pass = None;
                    publish(&cx, &mut last);
                }
                Err(error) => tracing::debug!(code = ?error.code, "analysis pass failed"),
            },
            () = cx.rt.sleep_ms(wait.unwrap_or_default()), if allowed && pass.is_none() && wait.is_some() => {
                due = None;
                let owner = cx.clone();
                pass = Some(Analyzer::run(
                    db.clone(),
                    move |track| Box::pin(open(owner.clone(), track)),
                    cx.rt.clone(),
                    budget.subscribe(),
                ));
            }
        }
    }
}

#[derive(Default)]
struct StreamAnalysis {
    ready: watch::Sender<()>,
    decoding: tokio::sync::Mutex<()>,
}

/// Measures what was played from a server once all of it is here. Nothing is loaded for this alone.
async fn streams(cx: EngineCx, mut events: mpsc::UnboundedReceiver<Event>) {
    let Ok(db) = cx.db() else { return };
    let repo = MediaRepo::new(db.clone());
    let streams = cx.state::<StreamAnalysis>();
    let mut waiting: VecDeque<(TrackId, Input)> = VecDeque::new();
    let mut job: Option<BoxFut<'static, Result<Vec<u8>, CoreError>>> = None;
    loop {
        if job.is_none()
            && let Some((track, input)) = waiting.pop_front()
        {
            job = Some(Box::pin(keep(cx.clone(), repo.clone(), track, input)));
        }
        tokio::select! {
            biased;
            () = cx.stopping() => return,
            Some(event) = events.recv() => {
                if matches!(event, Event::TrackAnalysed { .. }) {
                    streams.ready.send_replace(());
                    continue;
                }
                let Event::StreamArrived { track, format, path } = event else { continue };
                // The file is gone when the song is, but not for whoever has it open.
                match Files.open(StreamSource::File { path }).await {
                    Ok(opened) => {
                        if waiting.len() == STREAMS {
                            waiting.pop_front();
                        }
                        waiting.push_back((track, (opened.bytes, format)));
                    }
                    Err(error) => tracing::debug!(code = ?error.code, "could not open a finished stream"),
                }
            }
            result = async {
                match &mut job {
                    Some(job) => job.await,
                    None => pending().await,
                }
            } => {
                job = None;
                if let Err(error) = result {
                    tracing::debug!(code = ?error.code, "could not measure a finished stream");
                }
            }
        }
    }
}

async fn keep(cx: EngineCx, repo: MediaRepo, track: TrackId, input: Input) -> Result<Vec<u8>, CoreError> {
    // The temporary file event and the completed cache copy can race.
    let streams = cx.state::<StreamAnalysis>();
    let _guard = streams.decoding.lock().await;
    if let Some(peaks) = stored(&repo, track).await {
        // A library pass can save the row long before its final notification.
        streams.ready.send_replace(());
        return Ok(peaks);
    }
    measure_input(&cx, &repo, track, input).await
}

fn online(current: &PlaybackSlice, track: TrackId) -> Option<(VersionId, AudioFormat)> {
    let song = current.track.as_ref().filter(|song| song.id == track)?;
    let version = song.versions.iter().find(|version| {
        version.availability == Availability::Online && current.version.is_none_or(|id| id == version.id)
    })?;
    Some((version.id, version.format))
}

/// RAM streams have no temporary file event. Disk copies may already be in the
/// playback cache, or become available after the temporary file has gone away.
async fn cached(cx: &EngineCx, version: VersionId, format: AudioFormat) -> Input {
    loop {
        let opened = match cx.local(version).await {
            Some(file @ StreamSource::File { .. }) => Some(Files.open(file).await),
            Some(StreamSource::Blob { key }) => Some(cx.state::<SongCache>().open(&key)),
            _ => None,
        };
        match opened {
            Some(Ok(opened)) => return (opened.bytes, format),
            Some(Err(error)) => tracing::debug!(code = ?error.code, "could not open cached stream"),
            None => {}
        }
        // A same-size replacement need not change the downloads slice. Check
        // only the local index, independently of the playback position ticks.
        cx.rt.sleep_ms(1_000).await;
    }
}

async fn streamed(cx: &EngineCx, repo: &MediaRepo, track: TrackId) -> Vec<u8> {
    let mut measured = cx.state::<StreamAnalysis>().ready.subscribe();
    let mut playback = cx.slices.playback.watch();
    // Subscribe before checking the store so a concurrent save cannot be missed.
    loop {
        if let Some(peaks) = stored(repo, track).await {
            return peaks;
        }
        let Some((version, format)) = online(&playback.borrow_and_update(), track) else {
            return Vec::new();
        };
        let input = tokio::select! {
            biased;
            () = cx.stopping() => return Vec::new(),
            Ok(()) = measured.changed() => continue,
            _ = playback.wait_for(|slice| online(slice, track) != Some((version, format))) => continue,
            input = cached(cx, version, format) => input,
        };
        return keep(cx.clone(), repo.clone(), track, input)
            .await
            .unwrap_or_else(|error| {
                tracing::debug!(code = ?error.code, "could not measure cached stream");
                Vec::new()
            });
    }
}

fn publish(cx: &EngineCx, last: &mut Option<TrackId>) {
    if let Some(track) = last.take() {
        cx.emit(Event::TrackAnalysed { track });
    }
}

async fn open(cx: EngineCx, id: TrackId) -> Option<Input> {
    let track = match cx.library().track(id).await {
        Ok(track) => track,
        Err(error) => {
            tracing::debug!(code = ?error.code, "could not read song for analysis");
            return None;
        }
    };
    let request = StreamRequest {
        max_kbps: None,
        accept: Vec::new(),
        start_ms: 0,
    };
    for version in track.versions {
        let file = match version.availability {
            Availability::Downloaded => cx.local(version.id).await,
            Availability::Local => {
                let Some(provider) = cx.providers.get(version.source) else {
                    continue;
                };
                if provider.kind() != SourceKind::Local {
                    continue;
                }
                match provider.resolve(&version.item, &request).await {
                    Ok(source) => Some(source),
                    Err(error) => {
                        tracing::debug!(code = ?error.code, "could not locate song for analysis");
                        continue;
                    }
                }
            }
            _ => continue,
        };
        if let Some(source @ StreamSource::File { .. }) = file {
            match Files.open(source).await {
                Ok(opened) => return Some((opened.bytes, version.format)),
                Err(error) => tracing::debug!(code = ?error.code, "could not open song for analysis"),
            }
        }
    }
    None
}

#[derive(Clone)]
struct Request {
    track: TrackId,
    answer: watch::Sender<Vec<u8>>,
}

#[derive(Default)]
struct Requests {
    active: Option<Request>,
    waiting: Option<Request>,
}

pub(super) async fn waveform(cx: &EngineCx, track: TrackId) -> Vec<u8> {
    let Ok(db) = cx.db() else { return Vec::new() };
    let repo = MediaRepo::new(db.clone());
    if let Some(peaks) = stored(&repo, track).await {
        return peaks;
    }
    let requests = cx.state::<Mutex<Requests>>();
    let mut reply = {
        let mut queue = requests.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(request) = queue.active.iter().chain(&queue.waiting).find(|r| r.track == track) {
            request.answer.subscribe()
        } else {
            let (answer, reply) = watch::channel(Vec::new());
            let request = Request { track, answer };
            if queue.active.is_none() {
                queue.active = Some(request.clone());
                cx.spawn(serve(cx.clone(), repo, request)).detach();
            } else {
                // Dropping the old sender releases everyone waiting for the previous song.
                queue.waiting = Some(request);
            }
            reply
        }
    };
    let _ = reply.changed().await;
    let peaks = reply.borrow().clone();
    if peaks.is_empty() {
        return streamed(cx, &MediaRepo::new(db.clone()), track).await;
    }
    peaks
}

async fn serve(cx: EngineCx, repo: MediaRepo, mut request: Request) {
    let requests = cx.state::<Mutex<Requests>>();
    loop {
        let result = tokio::select! {
            biased;
            () = cx.stopping() => return,
            () = request.answer.closed() => None,
            result = measure(&cx, &repo, request.track) => Some(result),
        };
        let mut queue = requests.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(result) = result {
            let peaks = result.unwrap_or_else(|error| {
                tracing::debug!(code = ?error.code, "waveform unavailable");
                Vec::new()
            });
            request.answer.send_replace(peaks);
        } else if !request.answer.is_closed() {
            // Another listener arrived as the last one left.
            continue;
        }
        queue.active = queue.waiting.take();
        let Some(next) = &queue.active else { return };
        request = next.clone();
    }
}

async fn stored(repo: &MediaRepo, track: TrackId) -> Option<Vec<u8>> {
    match repo.analysis(track).await {
        Ok(Some(row)) if row.algo_version == ALGO_VERSION => row.peaks.filter(|peaks| peaks.len() == 400),
        Err(error) => {
            tracing::debug!(code = ?error.code, "could not read waveform");
            None
        }
        _ => None,
    }
}

async fn measure(cx: &EngineCx, repo: &MediaRepo, track: TrackId) -> Result<Vec<u8>, CoreError> {
    // A previous request or the library pass may have finished while we waited.
    if let Some(peaks) = stored(repo, track).await {
        return Ok(peaks);
    }
    let Some(input) = open(cx.clone(), track).await else {
        return Ok(Vec::new());
    };
    measure_input(cx, repo, track, input).await
}

async fn measure_input(cx: &EngineCx, repo: &MediaRepo, track: TrackId, input: Input) -> Result<Vec<u8>, CoreError> {
    let row = measure_one(track, input, cx.rt.as_ref()).await?;
    let peaks = row.peaks.clone().unwrap_or_default();
    match repo.save_analysis(row).await {
        Ok(()) => cx.emit(Event::TrackAnalysed { track }),
        Err(error) => tracing::debug!(code = ?error.code, "could not cache waveform"),
    }
    Ok(peaks)
}
