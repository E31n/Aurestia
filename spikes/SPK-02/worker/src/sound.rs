//! Keeps the ring of the worklet full. The tone comes from a formula, so the worklet can check it. For every bit of it as much
//! FLAC is decoded, to have the work of a real player.

use std::io::Cursor;

use js_sys::{Array, Float32Array, Object, Reflect};
use spk02_shared::{Sound, ToPage};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use wasm_bindgen::prelude::*;
use web_sys::{MessageEvent, MessagePort};

use crate::{SOUND, tell};

/// So much lies ready in the worklet. It has to last while the worker does something else.
const RING_MS: f64 = 400.0;
const BLOCK_MS: f64 = 20.0;
static FLAC: &[u8] = include_bytes!("../../../../crates/au-testkit/fixtures/audio/hires.flac");

pub struct Feeder {
    port: MessagePort,
    rate: f64,
    generation: u32,
    /// In this generation, in frames.
    sent: f64,
    /// Where in the song the next block begins, in frames.
    at: f64,
    work: Option<Work>,
    told: u32,
}

impl Feeder {
    pub fn new(port: MessagePort) -> Self {
        let listen = Closure::<dyn FnMut(MessageEvent)>::new(|event: MessageEvent| {
            SOUND.with_borrow_mut(|sound| {
                if let Some(sound) = sound {
                    sound.hear(&event.data());
                }
            });
        });
        port.set_onmessage(Some(listen.as_ref().unchecked_ref()));
        listen.forget();
        Self {
            port,
            rate: 48_000.0,
            generation: 0,
            sent: 0.0,
            at: 0.0,
            work: Work::new(),
            told: 0,
        }
    }

    pub fn play(&mut self, on: bool, id: u32) {
        self.order(&[("play", on.into()), ("id", id.into())]);
    }

    pub fn seek(&mut self, ms: u32, id: u32) {
        self.generation += 1;
        self.sent = 0.0;
        self.at = f64::from(ms) / 1000.0 * self.rate;
        self.order(&[("generation", self.generation.into()), ("id", id.into())]);
        self.fill(0.0);
    }

    /// What the worklet says about 50 times a second.
    fn hear(&mut self, report: &JsValue) {
        let number = |name: &str| Reflect::get(report, &name.into()).ok().and_then(|value| value.as_f64());
        let read = |name: &str| number(name).unwrap_or(0.0);
        self.rate = number("rate").unwrap_or(self.rate);
        let ms = |frames: f64| frames / self.rate * 1000.0;
        if let Some(id) = number("acted") {
            tell(&ToPage::Acted {
                id: id as u32,
                at: read("now"),
            });
        }
        self.told += 1;
        if self.told % 10 == 0 {
            tell(&ToPage::Sound(Sound {
                played_ms: ms(read("played")),
                gaps: read("gaps") as u32,
                missing_ms: ms(read("missing")),
                jumps: read("jumps") as u32,
                ring_ms: ms(read("have")),
                least_ring_ms: ms(read("least")),
            }));
        }
        if read("generation") as u32 == self.generation {
            // What is on its way counts too.
            self.fill(read("have") + self.sent - read("got"));
        }
    }

    fn fill(&mut self, mut ready: f64) {
        let frames = (self.rate * BLOCK_MS / 1000.0).round();
        while ready < self.rate * RING_MS / 1000.0 {
            if let Some(work) = &mut self.work {
                work.decode(BLOCK_MS);
            }
            let block = Float32Array::new_with_length(frames as u32 * 2);
            let samples: Vec<f32> = (0..frames as u32)
                .flat_map(|frame| {
                    let turn = (self.at + f64::from(frame)) * 440.0 / self.rate;
                    let value = (turn.fract() * std::f64::consts::TAU).sin() as f32 * 0.5;
                    [value, value]
                })
                .collect();
            block.copy_from(&samples);
            let message = Object::new();
            let _ = Reflect::set(&message, &"samples".into(), &block.buffer());
            let _ = Reflect::set(&message, &"generation".into(), &self.generation.into());
            if self
                .port
                .post_message_with_transferable(&message, &Array::of1(&block.buffer()))
                .is_err()
            {
                return;
            }
            self.at += frames;
            self.sent += frames;
            ready += frames;
        }
    }

    fn order(&self, parts: &[(&str, JsValue)]) {
        let message = Object::new();
        for (name, value) in parts {
            let _ = Reflect::set(&message, &(*name).into(), value);
        }
        let _ = self.port.post_message(&message);
    }
}

/// Decodes the same short file again and again.
struct Work {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    rate: f64,
    /// Decoded, but not yet asked for.
    ahead_ms: f64,
}

impl Work {
    fn new() -> Option<Self> {
        let source = MediaSourceStream::new(Box::new(Cursor::new(FLAC)), Default::default());
        let format = symphonia::default::get_probe()
            .probe(
                &Hint::new(),
                source,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .ok()?;
        let track = format.default_track(TrackType::Audio)?;
        let params = track.codec_params.as_ref()?.audio()?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .ok()?;
        let (id, rate) = (track.id, f64::from(params.sample_rate?));
        Some(Self {
            format,
            decoder,
            track: id,
            rate,
            ahead_ms: 0.0,
        })
    }

    fn decode(&mut self, ms: f64) {
        while self.ahead_ms < ms {
            match self.format.next_packet() {
                Ok(Some(packet)) if packet.track_id == self.track => {
                    if let Ok(samples) = self.decoder.decode(&packet) {
                        self.ahead_ms += samples.frames() as f64 / self.rate * 1000.0;
                    }
                }
                Ok(Some(_)) => {}
                _ => match Self::new() {
                    Some(again) => {
                        *self = Self {
                            ahead_ms: self.ahead_ms,
                            ..again
                        }
                    }
                    None => return,
                },
            }
        }
        self.ahead_ms -= ms;
    }
}
