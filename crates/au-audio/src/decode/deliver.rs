//! Applies the head trim and a known length to chunks of decoded frames.

use au_contracts::error::{CoreError, ErrorCode};
use symphonia::core::audio::GenericAudioBufferRef;

pub(super) struct Deliver {
    channels: usize,
    pub skip_frames: u64,
    pub remaining_frames: Option<u64>,
}

impl Deliver {
    pub(super) fn new(channels: usize, skip_frames: u64, remaining_frames: Option<u64>) -> Self {
        Self {
            channels,
            skip_frames,
            remaining_frames,
        }
    }

    pub(super) fn take(&mut self, chunk: &[f32], out: &mut Vec<f32>) -> usize {
        if self.channels == 0 {
            return 0;
        }
        let frames = chunk.len() / self.channels;
        let mut start = 0usize;
        if self.skip_frames > 0 {
            let skip = usize::try_from(self.skip_frames).unwrap_or(usize::MAX);
            let dropped = skip.min(frames);
            self.skip_frames -= dropped as u64;
            start = dropped;
        }
        if start >= frames {
            return 0;
        }
        let mut take = frames - start;
        if let Some(remaining) = self.remaining_frames {
            let allow = usize::try_from(remaining).unwrap_or(usize::MAX);
            take = take.min(allow);
            self.remaining_frames = Some(remaining.saturating_sub(take as u64));
        }
        if take == 0 {
            return 0;
        }
        out.extend_from_slice(&chunk[start * self.channels..(start + take) * self.channels]);
        take
    }

    pub(super) fn channels(&self) -> usize {
        self.channels
    }

    pub(super) fn finish(&mut self) {
        self.skip_frames = 0;
        self.remaining_frames = Some(0);
    }
}

pub(super) fn copy_interleaved(
    buffer: &GenericAudioBufferRef<'_>,
    channels: usize,
    scratch: &mut Vec<f32>,
) -> Result<usize, CoreError> {
    let frames = buffer.frames();
    if frames == 0 {
        scratch.clear();
        return Ok(0);
    }
    if buffer.num_planes() != channels {
        return Err(CoreError::new(
            ErrorCode::Unsupported,
            "decoded audio changes channel count",
        ));
    }
    let samples = buffer.samples_interleaved();
    scratch.resize(samples, 0.0);
    buffer.copy_to_slice_interleaved(&mut scratch[..samples]);
    Ok(frames)
}
