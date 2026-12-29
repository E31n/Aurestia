//! Commands, decoder and device notifications, and time all meet here. Only this task emits events.

use std::sync::Arc;

use au_contracts::audio::{AudioEvent, AudioEvents, OutputDevice, PlayItem, PlayToken, Span};
use au_contracts::error::CoreError;
use au_contracts::rt::Runtime;
use tokio::sync::{broadcast, mpsc, watch};

use super::Command;
use super::output::Output;
use super::stream::Song;
use crate::bytes::ByteOpener;
use crate::output::{DeviceChange, Sink};
use crate::pipeline::{Cursor, Mode, Pipeline, frames};
use crate::short::{ShortSounds, Sound};

enum Wake {
    Command(Command),
    Sound(Sound),
    Change(Result<DeviceChange, broadcast::error::RecvError>),
    Stream(PlayToken, Result<(), CoreError>),
    Tick,
}

pub(super) struct Control {
    rt: Arc<dyn Runtime>,
    open: Arc<dyn ByteOpener>,
    output: Output,
    sounds: ShortSounds,
    events: Option<Arc<dyn AudioEvents>>,
    current: Option<Song>,
    next: Option<Song>,
    cursor: Option<Cursor>,
    range: Option<Span>,
    playing: bool,
    ambient_suspended: bool,
    opening_wait: bool,
    pause_at: Option<u64>,
    position_at: u64,
}

impl Control {
    pub fn new(
        rt: Arc<dyn Runtime>,
        sink: Box<dyn Sink>,
        open: Arc<dyn ByteOpener>,
        devices: watch::Sender<Vec<OutputDevice>>,
        sounds: ShortSounds,
        pipeline: Pipeline,
    ) -> Self {
        Self {
            rt,
            open,
            sounds,
            output: Output::new(sink, devices, pipeline),
            events: None,
            current: None,
            next: None,
            cursor: None,
            range: None,
            playing: false,
            ambient_suspended: false,
            opening_wait: false,
            pause_at: None,
            position_at: 0,
        }
    }

    pub async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>) {
        let mut watching = true;
        loop {
            let delay = self.delay(self.rt.mono_ms());
            let wake = tokio::select! {
                biased;
                change = self.output.changes.recv(), if watching => Wake::Change(change),
                command = commands.recv() => match command {
                    Some(command) => Wake::Command(command),
                    None => break,
                },
                Some(sound) = self.sounds.ready() => Wake::Sound(sound),
                (token, result) = Song::change(&mut self.current) => Wake::Stream(token, result),
                (token, result) = Song::change(&mut self.next) => Wake::Stream(token, result),
                () = self.rt.sleep_ms(delay), if self.current.is_some() || self.output.running() => Wake::Tick,
            };
            let now = self.rt.mono_ms();
            // A command may name the song that ended between this tick and the last one.
            self.sync(now);
            match wake {
                Wake::Command(command) => self.command(command, now),
                Wake::Sound(sound) => self.output.pipeline().sounds.start(sound),
                Wake::Stream(token, Ok(())) => self.arrived(token, now),
                Wake::Stream(token, Err(error)) => self.failed(token, error),
                Wake::Change(Err(broadcast::error::RecvError::Closed)) => watching = false,
                Wake::Change(change) => self.device_change(change.unwrap_or(DeviceChange::Changed), now),
                Wake::Tick => {
                    if self.playing
                        && self.cursor.is_none()
                        && !self.opening_wait
                        && let Some(song) = &self.current
                    {
                        self.opening_wait = true;
                        self.emit(AudioEvent::Waiting {
                            token: song.item.token,
                            on: true,
                        });
                    }
                }
            }
            self.maintain(now);
        }
    }

    fn delay(&self, now: u64) -> u64 {
        if self.playing {
            return 10.min(self.position_at.saturating_sub(now).max(1));
        }
        if self.sounds.busy() {
            return 10;
        }
        if let Some(at) = self.pause_at
            && self.output.running()
            && now.saturating_sub(at) < 10_000
        {
            let elapsed = now.saturating_sub(at);
            return if elapsed < 50 {
                10
            } else {
                250.min(10_000_u64.saturating_sub(elapsed).max(1))
            };
        }
        250
    }

    fn emit(&self, event: AudioEvent) {
        if let Some(ear) = &self.events {
            ear.on(event);
        }
    }

    fn sync(&mut self, now: u64) {
        let (cursor, events, changed) = self.output.pipeline().sync(now);
        self.cursor = cursor;
        for event in events {
            match &event {
                AudioEvent::Advanced { .. } => {
                    self.current = self.next.take();
                    self.output.pipeline().promote();
                    self.range = None;
                }
                AudioEvent::Ended { .. } => self.clear(false),
                _ => {}
            }
            self.emit(event);
        }
        if let Some(info) = changed
            && self.output.running()
        {
            let old = self.output.info.sample_rate_hz;
            self.output.info = info;
            self.publish_rate();
            self.cursor = self.cursor.map(|c| c.at_rate(old, info.sample_rate_hz));
            self.rebuild(self.mode());
        }
    }

    fn command(&mut self, command: Command, now: u64) {
        match command {
            Command::Start(ear) => self.events = Some(ear),
            Command::Load(item, start, autoplay) => {
                // Somebody wants the next song sooner: what has arrived of it is not fetched again.
                let ready = self.next.take().filter(|next| next.item.source == item.source);
                self.clear(self.playing && autoplay);
                let token = item.token;
                self.current = Some(match ready {
                    Some(song) => song.taken_up(*item, start),
                    None => Song::new(*item, start, &*self.open),
                });
                self.playing = autoplay;
                self.position_at = now + 250;
                self.pause_at = (!autoplay).then_some(now);
                self.arrived(token, now);
            }
            Command::Preload(item) => self.preload(item.map(|item| *item)),
            Command::Play if !self.playing && self.current.is_some() => {
                self.playing = true;
                self.pause_at = None;
                self.position_at = now + 250;
                if self.cursor.is_some() {
                    self.begin();
                }
            }
            Command::Pause if self.playing => {
                let mode = self.output.pipeline().pause_mode();
                self.pause(now, mode);
            }
            Command::Play | Command::Pause => {}
            Command::Stop => self.clear(false),
            Command::Seek(token, ms, seq) => {
                if let Some(song) = &mut self.current
                    && song.item.token == token
                    && seq > song.seq
                {
                    song.start_ms = ms;
                    song.seq = seq;
                    if self.cursor.is_none() {
                        self.output.pipeline().interrupt_opening();
                    }
                    if let Some(cursor) = &mut self.cursor {
                        cursor.frame = frames(ms, self.output.info.sample_rate_hz);
                        cursor.seq = seq;
                        self.rebuild(self.mode());
                        self.position(now);
                    }
                }
            }
            Command::Loop(range) => {
                self.range = range.filter(|span| span.start_ms < span.end_ms);
                if self.cursor.is_some() {
                    self.rebuild(self.mode());
                }
            }
            Command::Dsp(dsp) => self.output.pipeline().configure(dsp),
            Command::Ambient(layers) => {
                let mut pipe = self.output.pipeline();
                // Editing a layer that lost its device must not route it to new speakers.
                if !pipe.has_ambient() {
                    self.ambient_suspended = false;
                }
                pipe.ambient(layers);
            }
            Command::Sound(path, volume) => self.sounds.play(path, volume),
            Command::Output(wish) if self.output.wish != wish => {
                self.output.wish = wish;
                self.output.pipeline().discard_farewell();
                self.output.stop();
                if self.playing && self.cursor.is_some() {
                    self.begin();
                }
            }
            Command::Output(_) => {}
        }
    }

    fn clear(&mut self, skip: bool) {
        self.playing = false;
        self.opening_wait = false;
        self.pause_at = None;
        self.range = None;
        self.current = None;
        self.next = None;
        self.cursor = None;
        self.output.pipeline().clear(self.output.info, skip);
    }

    fn mode(&self) -> Mode {
        if self.playing { Mode::Play } else { Mode::Idle }
    }

    fn preload(&mut self, item: Option<PlayItem>) {
        self.next = item.map(|item| Song::new(item, 0, &*self.open));
        let rewind = self.output.pipeline().replace_next(
            self.current.as_ref().map(|s| &s.item),
            self.next.as_ref().map(|s| &s.item),
        );
        if rewind {
            self.rebuild(self.mode());
        }
    }

    fn arrived(&mut self, token: PlayToken, now: u64) {
        if let Some(song) = &mut self.next
            && song.item.token == token
        {
            let opened = song.prepare_next(self.output.info.sample_rate_hz);
            // It will be heard without another load, so its length is told now.
            if let Some((format, duration_ms)) = opened {
                self.emit(AudioEvent::Loaded {
                    token,
                    format,
                    duration_ms,
                });
            }
            return;
        }
        let Some(song) = self.current.as_ref().filter(|s| s.item.token == token) else {
            return;
        };
        if self.cursor.is_some() || song.source.is_none() {
            return;
        }
        self.emit(AudioEvent::Loaded {
            token,
            format: song.item.format,
            duration_ms: song.item.duration_ms,
        });
        self.cursor = Some(Cursor {
            token,
            seq: song.seq,
            frame: frames(song.start_ms, self.output.info.sample_rate_hz),
            heard: 0,
        });
        self.position_at = now + 250;
        self.begin();
    }

    fn publish_rate(&self) {
        if let Some(devices) = self.output.publish_rate() {
            self.emit(AudioEvent::OutputsChanged { devices });
        }
    }

    fn begin(&mut self) {
        let Some(cursor) = self.cursor else { return };
        if self.playing {
            let rate = self.current.as_ref().and_then(|s| s.item.format.sample_rate_hz);
            let old = self.output.info.sample_rate_hz;
            if let Err(error) = self.output.start(self.rt.clone(), rate) {
                self.failed(cursor.token, error);
                return;
            }
            self.publish_rate();
            self.ambient_suspended = false;
            self.cursor = Some(cursor.at_rate(old, self.output.info.sample_rate_hz));
        }
        self.rebuild(self.mode());
        if self.playing {
            self.emit(AudioEvent::Started { token: cursor.token });
        }
    }

    fn pause(&mut self, now: u64, mode: Mode) {
        self.playing = false;
        self.pause_at = Some(now);
        if let Some(cursor) = self.cursor {
            if matches!(mode, Mode::Idle) {
                self.output.pipeline().discard_farewell();
            }
            self.rebuild(mode);
            self.emit(AudioEvent::Paused { token: cursor.token });
        } else if let Some(song) = &self.current {
            let mut pipe = self.output.pipeline();
            pipe.interrupt_opening();
            if matches!(mode, Mode::Idle) {
                pipe.discard_farewell();
            }
            drop(pipe);
            let token = song.item.token;
            if std::mem::take(&mut self.opening_wait) {
                self.emit(AudioEvent::Waiting { token, on: false });
            }
            self.emit(AudioEvent::Paused { token });
        }
    }

    fn device_change(&mut self, change: DeviceChange, now: u64) {
        if let DeviceChange::Lost(device) = change
            && self.output.key.as_ref() == Some(&device)
        {
            self.output.stop();
            self.output.pipeline().sounds.stop();
            self.ambient_suspended = true;
            if self.playing {
                self.pause(now, Mode::Idle);
            }
            self.emit(AudioEvent::OutputLost { device });
        }
        let devices = self.output.refresh();
        self.emit(AudioEvent::OutputsChanged { devices });
    }

    fn failed(&mut self, token: PlayToken, error: CoreError) {
        if self.next.as_ref().is_some_and(|s| s.item.token == token) {
            self.preload(None);
        } else if self.current.as_ref().is_some_and(|s| s.item.token == token) {
            self.clear(false);
        } else {
            return;
        }
        self.emit(AudioEvent::Failed { token, error });
    }

    fn position(&mut self, now: u64) {
        if let Some(cursor) = self.cursor {
            self.emit(cursor.position(self.output.info.sample_rate_hz, now));
        }
        self.position_at = now + 250;
    }

    fn rebuild(&mut self, mode: Mode) {
        let info = self.output.info;
        let rate = info.sample_rate_hz;
        let mut initial = None;
        if let (Some(current), Some(cursor)) = (&mut self.current, &mut self.cursor)
            && let Some(source) = &mut current.source
        {
            cursor.frame = source.reset(cursor.frame, rate, current.item.trim, self.range);
            let token = cursor.token;
            // A seek publishes its first packets and Place::Now together. Never hold the
            // producer lock across a file read, a decoder seek or a resampler allocation.
            match source.read((rate as usize / 2).max(1)) {
                Ok(batch) => initial = Some((token, batch)),
                Err(error) => {
                    self.failed(token, error);
                    return;
                }
            }
        }
        if let Some(next) = &mut self.next {
            next.reset_next(rate);
        }
        let mut pipe = self.output.pipeline();
        pipe.reset(
            info,
            self.cursor,
            mode,
            self.current.as_ref().map(|s| &s.item),
            self.next.as_ref().map(|s| &s.item),
        );
        if let Some((token, batch)) = initial {
            if std::mem::take(&mut self.opening_wait) {
                pipe.waiting_for_first_frame();
            }
            pipe.feed(token, batch);
        }
    }

    fn maintain(&mut self, now: u64) {
        let mut reports = Vec::new();
        let mut failure = None;
        for (slot, seconds) in [(&mut self.current, 2), (&mut self.next, 5)] {
            if let Some(song) = slot {
                song.report(now, &mut reports);
                if let Err(error) = song.fill(&self.output, seconds) {
                    failure = Some((song.item.token, error));
                    break;
                }
            }
        }
        for event in reports {
            self.emit(event);
        }
        if let Some((token, error)) = failure {
            self.failed(token, error);
        }
        if self.playing && now >= self.position_at {
            self.position(now);
        }
        if self.playing && self.output.running() {
            return;
        }
        let busy = self.sounds.busy()
            || (self.output.running() && self.output.pipeline().fading_out())
            || (!self.ambient_suspended && self.output.pipeline().ambient_busy(now, self.output.running()));
        if busy && !self.output.running() {
            let old = self.output.info.sample_rate_hz;
            if self.output.start(self.rt.clone(), None).is_ok() {
                self.publish_rate();
                self.cursor = self.cursor.map(|c| c.at_rate(old, self.output.info.sample_rate_hz));
                self.ambient_suspended = false;
                // Starting an effect must not open or seek a paused track.
                self.output
                    .pipeline()
                    .reset(self.output.info, self.cursor, Mode::Idle, None, None);
            } else {
                self.output.pipeline().sounds.stop();
                self.ambient_suspended = true;
            }
        } else if !self.playing && !busy && self.pause_at.is_none_or(|at| now.saturating_sub(at) >= 10_000) {
            self.output.stop();
        }
    }
}
