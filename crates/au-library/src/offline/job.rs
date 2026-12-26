//! One download: resolve the source, stream into a `.part`, resume from it when the connection drops.

mod helpers;

use au_contracts::engine::Quality;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::ids::{SourceId, VersionId};
use au_contracts::platform::{Files, Service};
use au_contracts::provider::{MediaProvider, Providers, StreamSource};
use au_contracts::rt::{BoxFut, Runtime};
use au_net::http::{Net, Request, Retry};
use tokio::sync::mpsc::UnboundedSender;

use self::helpers::{
    FLUSH_BYTES, discard, flush_buffer, hide, next_chunk, partial, progressed, quality_request, report_progress,
    retry_after, room, save_error, storage_error,
};
use super::meta::{self, JobMeta};
use super::worker::{Event, Outcome};
use super::{FreeBytes, file_len, remove_if_there};

const MAX_RESTARTS: u32 = 3;

pub(crate) struct JobSpec {
    pub(crate) version: VersionId,
    pub(crate) source: SourceId,
    pub(crate) item: String,
    pub(crate) quality: Quality,
    pub(crate) parts_dir: String,
    pub(crate) part_name: String,
    pub(crate) part_path: String,
    pub(crate) meta_path: String,
    pub(crate) reserve_bytes: u64,
    pub(crate) free_bytes: Option<FreeBytes>,
}

pub(crate) fn run(
    rt: std::sync::Arc<dyn Runtime>,
    net: std::sync::Arc<Net>,
    files: std::sync::Arc<dyn Files>,
    providers: std::sync::Arc<dyn Providers>,
    spec: JobSpec,
    events: UnboundedSender<Event>,
    generation: u64,
) -> BoxFut<'static, ()> {
    Box::pin(async move {
        let outcome = execute(
            rt.as_ref(),
            net.as_ref(),
            files.as_ref(),
            providers.as_ref(),
            &spec,
            &events,
            generation,
        )
        .await;
        let _ = events.send(Event::Finished {
            version: spec.version,
            generation,
            outcome,
        });
    })
}

async fn execute(
    rt: &dyn Runtime,
    net: &Net,
    files: &dyn Files,
    providers: &dyn Providers,
    spec: &JobSpec,
    events: &UnboundedSender<Event>,
    generation: u64,
) -> Outcome {
    let part_len = file_len(files, &spec.parts_dir, &spec.part_name).await.unwrap_or(0);
    let mut meta = meta::load(files, &spec.meta_path).await;
    if part_len == 0 {
        meta = None;
        remove_if_there(files, &spec.meta_path).await;
    } else if meta.is_none() {
        remove_if_there(files, &spec.part_path).await;
    }
    let mut furthest = part_len;
    let mut failures = 0u32;
    let mut restarts = 0u32;
    let mut auth_retried = false;
    let mut expired_retries = 0u32;
    let mut last_progress: Option<u64> = None;

    loop {
        let mut part_len = match file_len(files, &spec.parts_dir, &spec.part_name).await {
            Ok(len) => len,
            Err(error) => {
                return Outcome::Failed {
                    error: hide(error, "the downloads folder cannot be read"),
                    bytes_done: 0,
                    bytes_total: meta.as_ref().and_then(|m| m.total),
                };
            }
        };
        if let Some(m) = &meta {
            if m.quality != spec.quality || m.format.is_none() || m.total.is_some_and(|total| part_len > total) {
                discard(files, spec, &mut part_len, &mut meta).await;
            }
        } else if part_len > 0 {
            remove_if_there(files, &spec.part_path).await;
            part_len = 0;
        }
        if let Some(m) = &meta
            && m.quality == spec.quality
            && m.total == Some(part_len)
            && let Some(format) = m.format
            && part_len > 0
        {
            return Outcome::Done {
                bytes: part_len,
                format,
            };
        }
        let mut total = meta.as_ref().and_then(|m| m.total);

        let Some(provider) = providers.get(spec.source) else {
            return Outcome::Failed {
                error: CoreError::new(ErrorCode::Offline, "the download source is not available")
                    .from_source(spec.source),
                bytes_done: part_len,
                bytes_total: total,
            };
        };
        let request = quality_request(spec.quality);
        let source = match MediaProvider::resolve(provider.as_ref(), &spec.item, &request).await {
            Ok(source) => source,
            Err(error) => {
                let error = hide(error, "the download source could not resolve the song");
                if let Some(outcome) = retry_after(rt, &mut failures, false, error, part_len, total).await {
                    return outcome;
                }
                continue;
            }
        };
        let (url, headers, supports_range, content_length, expires_at, resolved_format) = match source {
            StreamSource::File { path } => return Outcome::Local { path },
            StreamSource::Http {
                url,
                headers,
                supports_range,
                content_length,
                expires_at,
                format,
            } => (url, headers, supports_range, content_length, expires_at, format),
            _ => {
                return Outcome::Failed {
                    error: CoreError::new(ErrorCode::Unsupported, "this stream cannot be downloaded")
                        .from_source(spec.source),
                    bytes_done: part_len,
                    bytes_total: total,
                };
            }
        };
        if expires_at.is_some_and(|at| rt.unix_ms() >= at) {
            expired_retries = expired_retries.saturating_add(1);
            if expired_retries > 2 {
                return Outcome::Failed {
                    error: CoreError::new(ErrorCode::Unauthorized, "the stream address expired")
                        .from_source(spec.source),
                    bytes_done: part_len,
                    bytes_total: total,
                };
            }
            continue;
        }
        expired_retries = 0;

        let mut resume = false;
        let mut validator: Option<String> = None;
        if part_len > 0 {
            if let Some(m) = &meta {
                let same_quality = m.quality == spec.quality;
                let same_length = match (m.total, content_length) {
                    (Some(old), Some(new)) => old == new,
                    _ => true,
                };
                let fits = same_quality && m.format.is_some() && part_len <= m.total.unwrap_or(u64::MAX) && same_length;
                if fits && supports_range && (m.validator().is_some() || m.total.is_some()) {
                    resume = true;
                    validator = m.validator().map(str::to_owned);
                }
            }
            if !resume {
                discard(files, spec, &mut part_len, &mut meta).await;
                total = None;
            }
        }

        let parsed = match url.expose().parse() {
            Ok(url) => url,
            Err(_) => {
                return Outcome::Failed {
                    error: CoreError::new(ErrorCode::InvalidInput, "the stream address cannot be used")
                        .from_source(spec.source),
                    bytes_done: part_len,
                    bytes_total: total,
                };
            }
        };
        let mut request = Request::get(parsed, Service::Source(spec.source));
        for header in headers {
            request.headers.append(header.name, header.value.expose());
        }
        request.headers.remove("range");
        request.headers.remove("if-range");
        request.headers.remove("accept-encoding");
        #[cfg(not(target_family = "wasm"))]
        request.headers.insert("accept-encoding", "identity");
        if resume {
            request.headers.insert("range", format!("bytes={part_len}-"));
            if let Some(validator) = &validator {
                request.headers.insert("if-range", validator.clone());
            }
        }
        request.retry = Retry::NONE;

        let mut body = match net.open(request).await {
            Ok(body) => {
                auth_retried = false;
                body
            }
            Err(error) => {
                if matches!(&error.code, ErrorCode::Unauthorized | ErrorCode::PermissionDenied)
                    && !auth_retried
                    && expires_at.is_some()
                {
                    auth_retried = true;
                    continue;
                }
                if matches!(&error.code, ErrorCode::InvalidInput) && part_len > 0 && error.message.contains("HTTP 416")
                {
                    discard(files, spec, &mut part_len, &mut meta).await;
                    total = None;
                    restarts = restarts.saturating_add(1);
                    if restarts > MAX_RESTARTS {
                        return Outcome::Failed {
                            error: CoreError::new(ErrorCode::Conflict, "the remote file kept changing"),
                            bytes_done: part_len,
                            bytes_total: total,
                        };
                    }
                    continue;
                }
                let error = hide(error, "the download request failed");
                if let Some(outcome) = retry_after(rt, &mut failures, false, error, part_len, total).await {
                    return outcome;
                }
                continue;
            }
        };

        let status = body.status();
        if status != 200 && status != 206 {
            let error = CoreError::new(ErrorCode::Corrupt, "the download response has an unexpected status");
            if let Some(outcome) = retry_after(rt, &mut failures, false, error, part_len, total).await {
                return outcome;
            }
            continue;
        }
        if body.headers().is_html() {
            return Outcome::Failed {
                error: CoreError::new(ErrorCode::Corrupt, "the download returned a web page"),
                bytes_done: part_len,
                bytes_total: total,
            };
        }
        if body
            .headers()
            .get("content-encoding")
            .is_some_and(|value| !value.eq_ignore_ascii_case("identity"))
        {
            return Outcome::Failed {
                error: CoreError::new(ErrorCode::Corrupt, "the download was compressed by the server"),
                bytes_done: part_len,
                bytes_total: total,
            };
        }
        let new_etag = body.headers().get("etag").map(str::to_owned);
        let new_modified = body.headers().get("last-modified").map(str::to_owned);

        let start_at;
        let expected_end;
        let new_total;
        let new_meta;
        if status == 206 {
            if !resume {
                let error = CoreError::new(ErrorCode::Corrupt, "the server sent part of a file unprompted");
                if let Some(outcome) = retry_after(rt, &mut failures, false, error, part_len, total).await {
                    return outcome;
                }
                continue;
            }
            let (end, range_total) = match partial(&body, part_len) {
                Ok(value) => value,
                Err(error) => {
                    return Outcome::Failed {
                        error,
                        bytes_done: part_len,
                        bytes_total: total,
                    };
                }
            };
            let changed = match meta.as_ref() {
                Some(m) => {
                    let etag_changed = match (&m.etag, &new_etag) {
                        (Some(old), Some(new)) => old != new,
                        (Some(_), None) => true,
                        (None, _) => false,
                    };
                    let modified_changed = if m.etag.is_none() {
                        match (&m.modified, &new_modified) {
                            (Some(old), Some(new)) => old != new,
                            (Some(_), None) => true,
                            (None, _) => false,
                        }
                    } else {
                        false
                    };
                    let total_changed = match (m.total, range_total) {
                        (Some(old), Some(new)) => old != new,
                        (Some(_), None) => validator.is_none(),
                        _ => false,
                    };
                    etag_changed || modified_changed || total_changed
                }
                None => true,
            };
            if changed {
                discard(files, spec, &mut part_len, &mut meta).await;
                total = None;
                restarts = restarts.saturating_add(1);
                if restarts > MAX_RESTARTS {
                    return Outcome::Failed {
                        error: CoreError::new(ErrorCode::Conflict, "the remote file kept changing"),
                        bytes_done: part_len,
                        bytes_total: total,
                    };
                }
                continue;
            }
            start_at = part_len;
            expected_end = Some(end);
            new_total = range_total.or(total);
            new_meta = JobMeta {
                quality: spec.quality,
                etag: new_etag,
                modified: new_modified,
                total: new_total,
                format: Some(resolved_format),
            };
        } else {
            if part_len > 0 || meta.is_some() {
                discard(files, spec, &mut part_len, &mut meta).await;
            }
            start_at = 0;
            let len = body.content_length();
            expected_end = len;
            new_total = len;
            new_meta = JobMeta {
                quality: spec.quality,
                etag: new_etag,
                modified: new_modified,
                total: len,
                format: Some(resolved_format),
            };
        }

        let need = new_total.map_or(0, |total| total.saturating_sub(start_at));
        if !room(spec, need) {
            return Outcome::Paused {
                error: storage_error("not enough free space while keeping the reserve"),
                bytes_done: start_at,
                bytes_total: new_total,
            };
        }
        if status == 200
            && let Err(error) = files.write(&spec.part_path, Vec::new()).await
        {
            return save_error(error, start_at, new_total);
        }
        if let Err(error) = meta::save(files, &spec.meta_path, &new_meta).await {
            return save_error(error, start_at, new_total);
        }
        meta = Some(new_meta);
        total = new_total;

        let mut at = start_at;
        let mut buffer: Vec<u8> = Vec::new();
        let mut interrupted: Option<CoreError> = None;
        while let Some(item) = next_chunk(rt, &mut body).await {
            let chunk = match item {
                Ok(chunk) => chunk,
                Err(error) => {
                    interrupted = Some(hide(error, "the download was interrupted"));
                    break;
                }
            };
            if chunk.is_empty() {
                continue;
            }
            buffer.extend_from_slice(&chunk);
            if buffer.len() >= FLUSH_BYTES {
                if !room(spec, buffer.len() as u64) {
                    return Outcome::Paused {
                        error: storage_error("not enough free space while keeping the reserve"),
                        bytes_done: at,
                        bytes_total: new_total,
                    };
                }
                if let Err(error) = flush_buffer(files, &spec.part_path, &mut buffer, &mut at).await {
                    let actual = file_len(files, &spec.parts_dir, &spec.part_name).await.unwrap_or(at);
                    return save_error(error, actual, new_total);
                }
                report_progress(rt, events, spec, generation, &mut last_progress, at, new_total);
            }
        }
        drop(body);
        if !buffer.is_empty() && !room(spec, buffer.len() as u64) {
            return Outcome::Paused {
                error: storage_error("not enough free space while keeping the reserve"),
                bytes_done: at,
                bytes_total: new_total,
            };
        }
        if let Err(error) = flush_buffer(files, &spec.part_path, &mut buffer, &mut at).await {
            let actual = file_len(files, &spec.parts_dir, &spec.part_name).await.unwrap_or(at);
            return save_error(error, actual, new_total);
        }
        report_progress(rt, events, spec, generation, &mut last_progress, at, new_total);

        let advanced = progressed(&mut furthest, at);
        if let Some(error) = interrupted {
            if let Some(outcome) = retry_after(rt, &mut failures, advanced, error, at, new_total).await {
                return outcome;
            }
            continue;
        }
        match expected_end {
            Some(end) if at < end => {
                let error = CoreError::new(ErrorCode::Offline, "the download ended before its announced length");
                if let Some(outcome) = retry_after(rt, &mut failures, advanced, error, at, new_total).await {
                    return outcome;
                }
                continue;
            }
            Some(end) if at > end => {
                return Outcome::Failed {
                    error: CoreError::new(ErrorCode::Corrupt, "the download is longer than announced"),
                    bytes_done: at,
                    bytes_total: new_total,
                };
            }
            _ => {}
        }
        if let Some(t) = new_total
            && at < t
        {
            if advanced {
                failures = 0;
                continue;
            }
            let error = CoreError::new(ErrorCode::Offline, "the download ended early");
            if let Some(outcome) = retry_after(rt, &mut failures, false, error, at, new_total).await {
                return outcome;
            }
            continue;
        }
        if let Some(t) = new_total
            && at > t
        {
            return Outcome::Failed {
                error: CoreError::new(ErrorCode::Corrupt, "the download is longer than announced"),
                bytes_done: at,
                bytes_total: new_total,
            };
        }
        if at == 0 {
            return Outcome::Failed {
                error: CoreError::new(ErrorCode::Corrupt, "the download was empty"),
                bytes_done: 0,
                bytes_total: new_total,
            };
        }
        let actual = match file_len(files, &spec.parts_dir, &spec.part_name).await {
            Ok(len) => len,
            Err(error) => {
                return Outcome::Failed {
                    error: hide(error, "the downloads folder cannot be read"),
                    bytes_done: at,
                    bytes_total: new_total,
                };
            }
        };
        if actual != at {
            return Outcome::Failed {
                error: CoreError::new(ErrorCode::Corrupt, "the downloaded file has an unexpected length"),
                bytes_done: actual,
                bytes_total: new_total.or(Some(at)),
            };
        }
        return Outcome::Done {
            bytes: at,
            format: resolved_format,
        };
    }
}
