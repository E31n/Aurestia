//! Short sounds have their own queue. A decoded clip or a worklet receipt wakes the mixer even before the first song.

use au_contracts::audio::DspSettings;
use au_contracts::rt::{Runtime, TaskHandle};
use au_dsp::chain::Block;
use js_sys::{Array, Float32Array};
use tokio::sync::mpsc;
use web_sys::MessagePort;

use crate::short::{Mixer, ShortSounds};

// Two 10 ms blocks, including any still in transit. A burst of play requests must never crowd out receipts.
const BLOCKS: usize = 2;

pub(super) struct Effects {
    requests: mpsc::Sender<(String, f32)>,
    credits: mpsc::Sender<()>,
    _task: TaskHandle,
}

impl Effects {
    pub fn new(rt: &dyn Runtime, sounds: ShortSounds, feed: MessagePort, rate: u32) -> Self {
        let (requests, receive) = mpsc::channel(32);
        let (credits, consumed) = mpsc::channel(BLOCKS);
        let mut mixer = sounds.mixer();
        mixer.configure(
            &DspSettings {
                volume: 1.0,
                ..Default::default()
            },
            rate,
        );
        let player = Player {
            sounds,
            mixer,
            feed,
            rate,
            samples: vec![0.0; (rate as usize / 100).max(1) * 2],
            outstanding: 0,
        };
        Self {
            requests,
            credits,
            _task: rt.spawn("au-audio-web-effects", Box::pin(player.run(receive, consumed))),
        }
    }

    pub fn play(&self, path: String, volume: f32) {
        let _ = self.requests.try_send((path, volume));
    }

    pub fn consumed(&self) {
        let _ = self.credits.try_send(());
    }
}

struct Player {
    sounds: ShortSounds,
    mixer: Mixer,
    feed: MessagePort,
    rate: u32,
    samples: Vec<f32>,
    outstanding: usize,
}

impl Player {
    async fn run(mut self, mut requests: mpsc::Receiver<(String, f32)>, mut consumed: mpsc::Receiver<()>) {
        loop {
            tokio::select! {
                biased;
                Some(()) = consumed.recv() => self.outstanding = self.outstanding.saturating_sub(1),
                Some(sound) = self.sounds.ready() => self.mixer.start(sound),
                Some((path, volume)) = requests.recv() => self.sounds.play(path, volume),
                else => break,
            }
            self.fill_effects();
        }
    }

    fn fill_effects(&mut self) {
        while self.outstanding < BLOCKS && self.sounds.busy() {
            // Transferred effects cannot be replaced. Retire finished voices and promote new ones at this boundary.
            self.mixer.begin(false, 0);
            if !self.sounds.busy() {
                break;
            }
            // The worklet applies app gain and mute once, to the sum of music and effects.
            self.samples.fill(0.0);
            self.mixer.mix(Block {
                samples: &mut self.samples,
                channels: 2,
                sample_rate: self.rate,
            });
            let pcm = Float32Array::from(self.samples.as_slice());
            let message = Array::of2(&"effect".into(), &pcm);
            if self
                .feed
                .post_message_with_transferable(&message, &Array::of1(&pcm.buffer()))
                .is_err()
            {
                self.mixer.stop();
                break;
            }
            self.outstanding += 1;
        }
    }
}
