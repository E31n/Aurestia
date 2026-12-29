//! One decoder task owns the cache. Requests for the same path, even during the
//! first open, share a decode and reach the mixer in request order.

use std::collections::VecDeque;
use std::io::{Cursor, Read};
use std::sync::Arc;

use au_contracts::model::{AudioFormat, Codec};
use au_contracts::provider::StreamSource;
use tokio::sync::mpsc;

use super::{Clip, Sound};
use crate::bytes::ByteOpener;
use crate::decode::{ByteSource, Decoded, Decoder};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
const CACHE_SIZE: usize = 16;

pub(super) async fn run(
    open: Arc<dyn ByteOpener>,
    mut requests: mpsc::Receiver<(String, f32)>,
    ready: mpsc::Sender<Sound>,
) {
    let mut cache = VecDeque::<Arc<Clip>>::with_capacity(CACHE_SIZE);
    while let Some((path, volume)) = requests.recv().await {
        let clip = match cache.iter().position(|clip| clip.path == path) {
            Some(index) => cache.remove(index),
            None => load(&*open, path).await.map(Arc::new),
        };
        let Some(clip) = clip else { continue };
        if cache.len() == CACHE_SIZE {
            cache.pop_front();
        }
        cache.push_back(clip.clone());
        if ready.send(Sound { clip, volume }).await.is_err() {
            break;
        }
    }
}

async fn load(open: &dyn ByteOpener, path: String) -> Option<Clip> {
    #[cfg(not(target_family = "wasm"))]
    let source = StreamSource::File { path: path.clone() };
    #[cfg(target_family = "wasm")]
    let source = StreamSource::Blob { key: path.clone() };
    let file = open.open(source).await.ok()?;
    if file.arrived.is_some() || file.bytes.is_live() || file.bytes.len().is_some_and(|len| len > MAX_BYTES) {
        return None;
    }

    // Bound the actual read too, for unknown lengths and files that grew after opening.
    let mut bytes = Vec::new();
    file.bytes.take(MAX_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let codec = match bytes.as_slice() {
        [b'R', b'I', b'F', b'F', a, b, c, d, b'W', b'A', b'V', b'E', ..] => {
            let size = u32::from_le_bytes([*a, *b, *c, *d]);
            if u64::from(size) + 8 > bytes.len() as u64 {
                return None;
            }
            Codec::Wav
        }
        [b'O', b'g', b'g', b'S', ..] => Codec::Vorbis,
        [b'I', b'D', b'3', ..] => Codec::Mp3,
        [0xff, second, ..] if second & 0xe0 == 0xe0 => Codec::Mp3,
        _ => return None,
    };
    let hint = AudioFormat {
        codec,
        sample_rate_hz: None,
        bit_depth: None,
        channels: None,
        bitrate_kbps: None,
    };
    let mut decoder = Decoder::open(Box::new(Cursor::new(bytes)), hint).ok()?;
    let format = decoder.format();
    if format.codec != codec && !(codec == Codec::Vorbis && format.codec == Codec::Opus) {
        return None;
    }
    let rate = format.sample_rate_hz?;
    let limit = u64::from(rate) * 10;
    if decoder.frames().is_some_and(|n| n > limit) {
        return None;
    }
    let channels = usize::from(format.channels?);
    let mut frames = Vec::new();
    let mut packet = Vec::new();
    while let Decoded::Frames(n) = decoder.next(&mut packet).ok()? {
        if frames.len() as u64 + n as u64 > limit {
            return None;
        }
        for frame in packet.chunks_exact(channels) {
            let (left, right) = match *frame {
                [mono] => (mono, mono),
                [left, right] => (left, right),
                _ => return None,
            };
            if !left.is_finite() || !right.is_finite() {
                return None;
            }
            frames.push([left.clamp(-1.0, 1.0), right.clamp(-1.0, 1.0)]);
        }
        packet.clear();
    }
    if frames.is_empty() || (codec == Codec::Wav && decoder.frames().is_some_and(|n| n != frames.len() as u64)) {
        return None;
    }
    Some(Clip { path, rate, frames })
}

impl ByteSource for Cursor<Vec<u8>> {
    fn len(&self) -> Option<u64> {
        Some(self.get_ref().len() as u64)
    }

    fn is_live(&self) -> bool {
        false
    }
}
