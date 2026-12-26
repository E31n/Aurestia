//! Helpers of one download attempt: retry timing, free space and byte ranges.

use au_contracts::engine::Quality;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::Codec;
use au_contracts::platform::Files;
use au_contracts::provider::StreamRequest;
use au_contracts::rt::Runtime;
use au_net::http::{BodyStream, retry_delay_ms};
use futures_util::StreamExt;
use tokio::sync::mpsc::UnboundedSender;

use super::JobSpec;
use crate::offline::worker::{Event, Outcome};

pub(super) const FLUSH_BYTES: usize = 256 * 1024;
const MAX_FAILURES: u32 = 5;

// A server that ignores Range can keep sending the same prefix forever.
pub(super) fn progressed(furthest: &mut u64, at: u64) -> bool {
    let advanced = at > *furthest;
    *furthest = (*furthest).max(at);
    advanced
}

// Net::open times out the response head. Match the player's idle timeout on the body.
pub(super) async fn next_chunk(rt: &dyn Runtime, body: &mut BodyStream) -> Option<Result<Vec<u8>, CoreError>> {
    tokio::select! {
        biased;
        chunk = body.next() => chunk,
        () = rt.sleep_ms(20_000) => Some(Err(CoreError::new(ErrorCode::Timeout, "the download stalled"))),
    }
}

pub(super) async fn discard(
    files: &dyn Files,
    spec: &JobSpec,
    part_len: &mut u64,
    meta: &mut Option<crate::offline::meta::JobMeta>,
) {
    crate::offline::remove_if_there(files, &spec.part_path).await;
    crate::offline::remove_if_there(files, &spec.meta_path).await;
    *part_len = 0;
    *meta = None;
}

pub(super) async fn flush_buffer(
    files: &dyn Files,
    part_path: &str,
    buffer: &mut Vec<u8>,
    at: &mut u64,
) -> Result<(), CoreError> {
    if buffer.is_empty() {
        return Ok(());
    }
    // Inspect the first buffered write so a split or mislabeled login page cannot become a saved song.
    if *at == 0 {
        let start = buffer
            .strip_prefix(b"\xef\xbb\xbf")
            .unwrap_or(buffer)
            .trim_ascii_start();
        if start.get(..5).is_some_and(|s| s.eq_ignore_ascii_case(b"<html"))
            || start
                .get(..14)
                .is_some_and(|s| s.eq_ignore_ascii_case(b"<!doctype html"))
        {
            return Err(CoreError::new(ErrorCode::Corrupt, "the download returned a web page"));
        }
    }
    let data = std::mem::take(buffer);
    let expected = at.saturating_add(data.len() as u64);
    let new_len = files.append(part_path, data).await?;
    if new_len != expected {
        return Err(CoreError::new(
            ErrorCode::Corrupt,
            "the downloaded file has an unexpected length",
        ));
    }
    *at = new_len;
    Ok(())
}

pub(super) fn report_progress(
    rt: &dyn Runtime,
    events: &UnboundedSender<Event>,
    spec: &JobSpec,
    generation: u64,
    last: &mut Option<u64>,
    at: u64,
    total: Option<u64>,
) {
    let now = rt.mono_ms();
    if last.is_none_or(|previous| now.saturating_sub(previous) >= 250) {
        *last = Some(now);
        let _ = events.send(Event::Progress {
            version: spec.version,
            generation,
            bytes_done: at,
            bytes_total: total,
        });
    }
}

pub(super) fn room(spec: &JobSpec, need: u64) -> bool {
    spec.free_bytes.as_ref().is_none_or(|free| {
        let available = (**free)();
        available.is_none_or(|bytes| bytes.saturating_sub(need) >= spec.reserve_bytes)
    })
}

pub(super) fn storage_error(message: &'static str) -> CoreError {
    CoreError::new(ErrorCode::StorageFull, message)
}

pub(super) fn save_error(error: CoreError, bytes_done: u64, bytes_total: Option<u64>) -> Outcome {
    if matches!(&error.code, ErrorCode::StorageFull) {
        Outcome::Paused {
            error: storage_error("the disk is full"),
            bytes_done,
            bytes_total,
        }
    } else {
        Outcome::Failed {
            error: hide(error, "the download could not be saved"),
            bytes_done,
            bytes_total,
        }
    }
}

pub(super) fn hide(error: CoreError, message: &'static str) -> CoreError {
    let CoreError { code, source, .. } = error;
    let out = CoreError::new(code, message);
    match source {
        Some(source) => out.from_source(source),
        None => out,
    }
}

fn is_retryable(error: &CoreError) -> bool {
    matches!(
        &error.code,
        ErrorCode::Offline | ErrorCode::Timeout | ErrorCode::RateLimited { .. } | ErrorCode::Internal
    )
}

pub(super) async fn retry_after(
    rt: &dyn Runtime,
    failures: &mut u32,
    progressed: bool,
    error: CoreError,
    bytes_done: u64,
    bytes_total: Option<u64>,
) -> Option<Outcome> {
    let retry_after_ms = match &error.code {
        ErrorCode::RateLimited { retry_after_ms } => *retry_after_ms,
        _ => None,
    };
    if !is_retryable(&error) {
        return Some(Outcome::Failed {
            error,
            bytes_done,
            bytes_total,
        });
    }
    if progressed {
        *failures = 0;
        retry_after_ms?;
    } else {
        *failures = (*failures).saturating_add(1);
        if *failures > MAX_FAILURES {
            return Some(Outcome::Failed {
                error,
                bytes_done,
                bytes_total,
            });
        }
    }
    let delay = retry_delay_ms((*failures).saturating_sub(1), retry_after_ms);
    rt.sleep_ms(delay).await;
    None
}

pub(super) fn quality_request(quality: Quality) -> StreamRequest {
    let max_kbps = match quality {
        Quality::Original => None,
        Quality::Kbps320 => Some(320),
        Quality::Kbps256 => Some(256),
        Quality::Kbps192 => Some(192),
        Quality::Kbps128 => Some(128),
        Quality::Kbps96 => Some(96),
        _ => None,
    };
    let accept = if max_kbps.is_some() {
        vec![Codec::Opus, Codec::Mp3]
    } else {
        Vec::new()
    };
    StreamRequest {
        max_kbps,
        accept,
        start_ms: 0,
    }
}

pub(super) fn partial(body: &BodyStream, at: u64) -> Result<(u64, Option<u64>), CoreError> {
    #[cfg(target_family = "wasm")]
    if !body.headers().contains("content-range") {
        let end = body
            .content_length()
            .filter(|&n| n > 0)
            .and_then(|n| at.checked_add(n))
            .ok_or_else(invalid_range)?;
        return Ok((end, Some(end)));
    }
    let value = body.headers().get("content-range").ok_or_else(invalid_range)?;
    let (unit, extent) = value.split_once(' ').ok_or_else(invalid_range)?;
    let (range, total) = extent.split_once('/').ok_or_else(invalid_range)?;
    let (start, last) = range.split_once('-').ok_or_else(invalid_range)?;
    let end = last
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or_else(invalid_range)?;
    if !unit.eq_ignore_ascii_case("bytes") || start.parse::<u64>().ok() != Some(at) || end <= at {
        return Err(invalid_range());
    }
    if body.content_length().is_some_and(|n| n != end - at) {
        return Err(invalid_range());
    }
    let len = if total == "*" {
        None
    } else {
        Some(total.parse().map_err(|_| invalid_range())?)
    };
    Ok((end, len))
}

fn invalid_range() -> CoreError {
    CoreError::new(ErrorCode::Corrupt, "invalid byte range in the download response")
}

#[cfg(test)]
mod tests {
    use super::*;
    use au_net::http::Headers;
    use au_testkit::FakeRuntime;

    #[test]
    fn a_stalled_body_times_out() {
        let rt = FakeRuntime::new();
        let mut body = BodyStream::from_stream(
            200,
            "https://example.test/".parse().unwrap(),
            Headers::new(),
            futures_util::stream::pending(),
        );
        let error = rt.block_on(next_chunk(rt.as_ref(), &mut body)).unwrap().unwrap_err();
        assert_eq!(error.code, ErrorCode::Timeout);
        assert_eq!(rt.mono_ms(), 20_000);
    }

    #[test]
    fn replaying_a_prefix_exhausts_the_retry_budget() {
        let rt = FakeRuntime::new();
        let mut furthest = 0;
        let mut failures = 0;
        for at in [100, 100, 50, 100, 90, 100, 100] {
            let error = CoreError::new(ErrorCode::Offline, "interrupted");
            let outcome = rt.block_on(retry_after(
                rt.as_ref(),
                &mut failures,
                progressed(&mut furthest, at),
                error,
                at,
                Some(200),
            ));
            if failures > MAX_FAILURES {
                assert!(matches!(outcome, Some(Outcome::Failed { .. })));
            } else {
                assert!(outcome.is_none());
            }
        }
        assert_eq!(failures, MAX_FAILURES + 1);
    }
}
