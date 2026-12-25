//! Speed and pitch before replay gain and EQ.

mod stream;

use au_contracts::audio::DspSettings;
use stream::{Stream, parameters};
use timestretch::{Parameters, PitchRatio, TempoRate};

use crate::chain::{LengthNode, Moved};

pub struct Stretcher {
    channels: usize,
    rate: u32,
    target: Parameters,
    stream: Option<Stream>,
    // Keep the old allocation until the next control call, even once its last sample is gone.
    tail: Option<Stream>,
    draining: bool,
    started: bool,
}

impl Stretcher {
    pub fn new() -> Self {
        Self {
            channels: 2,
            rate: 48_000,
            target: parameters(1.0, 0.0),
            stream: None,
            tail: None,
            draining: false,
            started: false,
        }
    }

    fn bypass(&self) -> bool {
        self.target.tempo == TempoRate::UNITY && self.target.pitch == PitchRatio::UNITY
    }

    fn drain(&mut self, output: &mut [f32]) -> usize {
        if self.draining
            && let Some(tail) = &mut self.tail
        {
            let made = tail.finish(output);
            self.draining = made != 0;
            return made;
        }
        0
    }
}

impl std::fmt::Debug for Stretcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stretcher")
            .field("channels", &self.channels)
            .field("rate", &self.rate)
            .field("target", &self.target)
            .field("delay_frames", &self.delay_frames())
            .finish_non_exhaustive()
    }
}

impl Default for Stretcher {
    fn default() -> Self {
        Self::new()
    }
}

impl LengthNode for Stretcher {
    fn configure(&mut self, dsp: &DspSettings, sample_rate: u32, channels: usize) {
        let target = parameters(dsp.speed, dsp.pitch_semitones);
        let channels = channels.max(1);
        if (sample_rate, channels) != (self.rate, self.channels) {
            self.rate = sample_rate;
            self.channels = channels;
            self.target = target;
            self.reset();
            return;
        }
        if !self.draining {
            self.tail = None;
        }
        if self.target == target {
            return;
        }
        self.target = target;
        if !self.started {
            self.reset();
        } else if self.draining {
            // A second change while draining only replaces the still-unstarted successor.
            self.stream = if self.bypass() {
                None
            } else {
                Stream::new(self.rate, channels, target, true)
            };
        } else if self.bypass() {
            self.tail = self.stream.take();
            if let Some(tail) = &mut self.tail {
                tail.retire();
                self.draining = true;
            }
        } else if let Some(stream) = &mut self.stream {
            stream.change(target);
        } else {
            self.stream = Stream::new(self.rate, channels, target, true);
        }
    }

    fn process(&mut self, input: &[f32], output: &mut [f32]) -> Moved {
        if output.len() < self.channels {
            return Moved::default();
        }
        if self.draining {
            let made = self.drain(output);
            if made > 0 {
                return Moved { used: 0, made };
            }
        }
        self.started |= input.len() >= self.channels;
        if let Some(stream) = &mut self.stream {
            return stream.process(input, output);
        }
        let frames = (input.len() / self.channels).min(output.len() / self.channels);
        let samples = frames * self.channels;
        output[..samples].copy_from_slice(&input[..samples]);
        Moved {
            used: frames,
            made: frames,
        }
    }

    fn finish(&mut self, output: &mut [f32]) -> usize {
        if output.len() < self.channels {
            return 0;
        }
        let made = self.drain(output);
        if made != 0 {
            return made;
        }
        self.stream.as_mut().map_or(0, |stream| stream.finish(output))
    }

    fn delay_frames(&self) -> usize {
        // Source lookahead and unread output are both still in song time. Output alignment
        // delay is zero, so no fixed startup offset belongs on the device clock.
        let active = if self.draining { &self.tail } else { &self.stream };
        active.as_ref().map_or(0, Stream::delay)
    }

    fn reset(&mut self) {
        self.started = false;
        self.draining = false;
        self.tail = None;
        self.stream = if self.bypass() {
            None
        } else {
            Stream::new(self.rate, self.channels, self.target, false)
        };
    }
}
