//! Only inspect complete files, with an independent cursor. A progressive MP3 has no reliable
//! frame count when it first opens, but the finished download can be indexed like a local file.

use au_audio::bytes::{ByteOpener as _, Files};
use au_audio::decode::{Decoded, Decoder};
use au_contracts::model::AudioFormat;
use au_contracts::provider::StreamSource;
use au_contracts::rt::Runtime;

// A second decoder is only a fallback. Bound both an up-front file index
// and the work of counting packets when the container supplies no clock.
const MAX_PROBE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_PACKETS: usize = 250_000;
const MAX_PROBE_MS: u64 = 30_000;

pub(super) async fn measure(path: String, hint: AudioFormat, rt: &dyn Runtime) -> Option<u32> {
    let file = Files.open(StreamSource::File { path: path.clone() }).await.ok()?;
    if !(1..=MAX_PROBE_BYTES).contains(&file.bytes.len()?) {
        return None;
    }
    let start = rt.mono_ms();
    let decoder = Decoder::open(file.bytes, hint);
    if let Ok(decoder) = &decoder
        && let Some(ms) = decoder.duration_ms()
    {
        return Some(ms);
    }
    #[cfg(not(target_family = "wasm"))]
    if let Ok(meta) = au_meta::read::read_file(std::path::Path::new(&path))
        && meta.track.duration_ms > 0
    {
        return Some(meta.track.duration_ms);
    }

    // Some containers supply neither a length tag nor a frame count. Count decoded frames up
    // to a clean EOF, yielding regularly so a long recording cannot monopolize a worker.
    let mut decoder = decoder.ok()?;
    let mut pcm = Vec::new();
    let mut frames = 0_u64;
    let mut since = rt.mono_ms();
    for _ in 0..MAX_PACKETS {
        if rt.mono_ms().saturating_sub(start) >= MAX_PROBE_MS {
            break;
        }
        pcm.clear();
        match decoder.next(&mut pcm).ok()? {
            Decoded::End => return milliseconds(frames, decoder.format()),
            Decoded::Frames(0) => return None,
            Decoded::Frames(count) => frames = frames.checked_add(count as u64)?,
        }
        let elapsed = rt.mono_ms().saturating_sub(since);
        if elapsed >= 4 {
            rt.sleep_ms(elapsed).await;
            since = rt.mono_ms();
        }
    }
    None
}

fn milliseconds(frames: u64, format: AudioFormat) -> Option<u32> {
    let rate = u64::from(format.sample_rate_hz?);
    let ms = frames.checked_mul(1_000)?.checked_div(rate)?;
    u32::try_from(ms).ok().filter(|ms| *ms > 0)
}
