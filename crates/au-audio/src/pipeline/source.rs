//! Control-side decoding. Every packet crossing to the renderer is already trimmed and at device rate.

use std::collections::VecDeque;

use au_contracts::audio::Span;
use au_contracts::error::{CoreError, ErrorCode};
use au_contracts::model::{AudioFormat, Trim};

use super::{frames, ms, scale};
use crate::decode::{Decoded, Decoder, is_not_yet};
use crate::output::Resampler;

pub(super) struct Packet {
    pub first: u64,
    pub stereo: Vec<f32>,
}

#[derive(Default)]
pub(crate) struct Batch {
    pub(super) packets: VecDeque<Packet>,
    pub(super) frames: usize,
    pub(super) end: bool,
}

/// A new decoder over the same bytes, for one that cannot go back: that of an MP3 of which not everything was here.
/// `true`: the beginning is enough. Otherwise it says "not yet" until everything is.
pub(crate) type Reopen = Box<dyn FnMut(bool) -> Result<Decoder, CoreError> + Send>;

pub(crate) struct Source {
    decoder: Decoder,
    reopen: Option<Reopen>,
    native: u32,
    channels: usize,
    rate: u32,
    next: u64,
    seek: bool,
    stop: Option<u64>,
    repeat: Option<u64>,
    first: u64,
    output: u64,
    converter: Resampler,
    discard: usize,
    scratch: Vec<f32>,
    pub blocked: bool,
    pub end: bool,
}

impl Source {
    pub fn new(decoder: Decoder, reopen: Option<Reopen>) -> Self {
        let format = decoder.format();
        let native = format.sample_rate_hz.unwrap_or(48_000).max(1);
        let channels = usize::from(format.channels.unwrap_or(2)).max(1);
        Self {
            decoder,
            reopen,
            native,
            channels,
            rate: native,
            next: 0,
            seek: false,
            stop: None,
            repeat: None,
            first: 0,
            output: 0,
            converter: Resampler::new(native, native, 2),
            discard: 0,
            scratch: Vec::new(),
            blocked: false,
            end: false,
        }
    }

    pub fn format(&self) -> AudioFormat {
        self.decoder.format()
    }

    pub fn duration_ms(&self, hint: u32) -> u32 {
        self.decoder
            .frames()
            .map(|n| ms(n, self.native))
            .filter(|ms| *ms > 0)
            .unwrap_or(hint)
    }

    pub fn reset(&mut self, at: u64, rate: u32, trim: Trim, range: Option<Span>) -> u64 {
        self.rate = rate;
        let last = self.decoder.frames().unwrap_or(u64::MAX);
        let end = trim.end_ms.map_or(last, |n| frames(n, self.native).min(last));
        let start = frames(trim.start_ms, self.native).min(end);
        let mut target = scale(at, self.native, rate).clamp(start, end);
        self.stop = (end != u64::MAX).then_some(end);
        self.repeat = None;
        if let Some(range) = range {
            let a = frames(range.start_ms, self.native).max(start);
            let b = frames(range.end_ms, self.native).min(end);
            if a < b {
                self.stop = Some(b);
                self.repeat = Some(a);
                if target >= b {
                    target = a;
                }
            }
        }
        self.restart(target);
        self.output
    }

    fn restart(&mut self, target: u64) {
        self.seek |= self.next != target || self.blocked;
        self.blocked = false;
        self.end = false;
        self.next = target;
        self.first = target;
        self.output = scale(target, self.rate, self.native);
        self.converter = Resampler::new(self.native, self.rate, 2);
        self.discard = self.converter.latency_frames();
    }

    pub fn arrived(&mut self) {
        if self.blocked {
            self.seek = true;
            self.blocked = false;
        }
    }

    pub fn read(&mut self, want: usize) -> Result<Batch, CoreError> {
        let mut batch = Batch::default();
        while batch.frames < want && !self.end && !self.blocked {
            if let Err(error) = self.packet(&mut batch) {
                if !is_not_yet(&error) {
                    return Err(error);
                }
                // A decoder can lose its packet position even when it appended no frames.
                self.blocked = true;
            }
        }
        batch.end = self.end;
        Ok(batch)
    }

    fn packet(&mut self, batch: &mut Batch) -> Result<(), CoreError> {
        if self.stop.is_some_and(|last| self.next >= last) {
            return self.finish(batch);
        }
        if self.seek {
            match (self.decoder.seek_frame(self.next), &mut self.reopen) {
                (Err(error), Some(reopen)) if error.code == ErrorCode::Unsupported => {
                    self.decoder = reopen(self.next == 0)?;
                    if self.next != 0 {
                        self.decoder.seek_frame(self.next)?;
                    }
                }
                (result, _) => result?,
            }
            self.seek = false;
        }
        self.scratch.clear();
        let Decoded::Frames(n) = self.decoder.next(&mut self.scratch)? else {
            return self.finish(batch);
        };
        let n = self.stop.map_or(n, |end| (end - self.next).min(n as u64) as usize);
        let mut stereo = Vec::with_capacity(n * 2);
        for frame in self.scratch.chunks_exact(self.channels).take(n) {
            stereo.extend_from_slice(&[frame[0], frame[1.min(self.channels - 1)]]);
        }
        self.next += n as u64;
        if self.rate == self.native {
            self.push(batch, stereo);
        } else {
            let mut converted = Vec::new();
            self.converter.process(&stereo, &mut converted);
            self.push(batch, converted);
        }
        if self.stop == Some(self.next) {
            self.finish(batch)?;
        }
        Ok(())
    }

    fn push(&mut self, batch: &mut Batch, mut stereo: Vec<f32>) {
        let skip = self.discard.min(stereo.len() / 2);
        if skip != 0 {
            stereo.drain(..2 * skip);
            self.discard -= skip;
        }
        let remaining = scale(self.next, self.rate, self.native).saturating_sub(self.output);
        let count = (stereo.len() / 2).min(remaining as usize);
        if count > 0 {
            stereo.truncate(count * 2);
            batch.packets.push_back(Packet {
                first: self.output,
                stereo,
            });
            self.output += count as u64;
            batch.frames += count;
        }
    }

    fn finish(&mut self, batch: &mut Batch) -> Result<(), CoreError> {
        // Flush the FFT window, retaining exactly the duration of the input. Padding never
        // reaches the next song, even when the last packet was shorter than a converter block.
        let target = scale(self.next, self.rate, self.native);
        if self.output < target {
            let padding = vec![0.0; 2 * (self.native as usize).clamp(2_048, 384_000)];
            let mut tail = Vec::new();
            for block in padding.chunks(4_096) {
                self.converter.process(block, &mut tail);
                if tail.len() / 2 >= self.discard + (target - self.output) as usize {
                    break;
                }
            }
            self.push(batch, tail);
            if self.output < target {
                return Err(CoreError::new(
                    ErrorCode::Unsupported,
                    "cannot convert the output sample rate",
                ));
            }
        }
        if let Some(start) = self.repeat.filter(|&start| self.next > start && self.next > self.first) {
            self.restart(start);
        } else {
            self.end = true;
        }
        Ok(())
    }
}
