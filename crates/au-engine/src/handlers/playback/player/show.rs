//! What the screens see: the two slices, and the songs that are needed for them.

use std::collections::BTreeSet;

use au_contracts::engine::{PlaybackSlice, QueueEntry, QueueItem, QueueSlice};
use au_contracts::ids::{TrackId, VersionId};

use super::Player;
use super::stage::{Play, Stage};
use crate::handlers::playback::message::{Effect, Question};
use crate::handlers::queue::item;
use crate::spine::Publishers;

impl Player {
    /// The version check belongs here, at the point the queue changes. While the database
    /// was writing, the backend might already have moved to a different occurrence.
    pub(super) fn reidentify(&mut self, from: TrackId, to: &QueueEntry, split: Option<VersionId>) {
        let follows = self
            .play
            .as_ref()
            .is_some_and(|play| play.track == from && (split.is_none() || Self::version_of(play) == split));
        if split.is_none() || follows {
            self.entries.replace_track(from, to, split.is_some());
        }
        if let Some(&picked) = self.picked.get(&from)
            && (split.is_none() || split == Some(picked))
        {
            self.picked.remove(&from);
            self.picked.entry(to.track).or_insert(picked);
        }
        if follows && let Some(play) = &mut self.play {
            play.track = to.track;
            if let Some(load) = play.stage.load_mut() {
                load.found.track.id = to.track;
            }
        }
        // Lookups and preloads can still refer to the old version set. Keep a loaded
        // track playing, but never let a stale asynchronous lookup replace it.
        if let Some(play) = &mut self.play
            && (play.track == from || play.track == to.track)
        {
            self.out.extend(play.switching.take().map(Effect::Forget));
            if matches!(play.stage, Stage::Finding { .. }) {
                self.find();
            }
        }
        let prepared = match &self.ahead.next {
            super::Next::Finding { track, .. } => Some(*track),
            super::Next::Ready(ready) => Some(ready.found.track.id),
            _ => None,
        };
        if prepared == Some(from) || prepared == Some(to.track) {
            self.drop_ahead();
        }
        self.songs.outdated();
    }

    /// Publishes what is true now. A song that the library has not told about yet stays away until it has: the title of
    /// the old one is better than none, and it only takes a moment.
    pub fn show(&mut self, slices: &Publishers) {
        let song = self.play.as_ref().map(|play| play.track);
        if song.is_none_or(|song| self.songs.is_known(song)) {
            slices.playback.update(|slice| self.show_playback(slice));
        }
        let newest = Some((self.entries.version(), self.songs.version()));
        if self.shown != newest && self.on_screen().iter().all(|song| self.songs.is_known(*song)) {
            slices.queue.update(|slice| self.show_queue(slice));
            self.shown = newest;
        }
    }

    fn show_playback(&mut self, slice: &mut PlaybackSlice) {
        let status = self.status();
        crate::handlers::practice::follow(slice, self.last_play, status);
        self.clock.set_loop(slice.loop_range, self.around.mono_ms);
        let play = self.play.as_ref();
        let load = self.load();
        let duration = if self.clock.end_ms > 0 {
            self.clock.end_ms
        } else {
            load.and_then(|current| self.loads.iter().find(|load| load.token == current.token))
                .and_then(|load| load.hint_ms)
                .filter(|&ms| ms >= self.clock.ms)
                .unwrap_or_default()
        };
        slice.status = status;
        slice.play = self.last_play;
        slice.track = play.and_then(|play| self.songs.get(play.track)).cloned();
        slice.loaded_trim = load
            .map(|load| load.found.track.trim)
            .filter(|cut| slice.track.as_ref().is_some_and(|track| track.trim != *cut));
        if let Some(track) = &mut slice.track
            && duration > 0
        {
            track.duration_ms = duration;
        }
        slice.version = play.and_then(Self::version_of);
        slice.format = load.map(|load| load.format);
        slice.position_ms = self.clock.ms;
        slice.at_mono_ms = self.clock.at_mono_ms;
        slice.seek_sequence = self.seek_sequence;
        slice.duration_ms = duration;
        slice.download_percent = load.and_then(|load| load.download_percent);
        slice.buffered = load.map(|load| load.buffered.clone()).unwrap_or_default();
        slice.dsp = self.sound.dsp.clone();
        slice.output = self.sound.output().cloned();
        slice.outputs.clone_from(&self.sound.outputs);
        slice.ambient.clone_from(&self.sound.ambient);
        slice.transcoded = load.is_some_and(|load| load.found.transcoded);
        slice.error = match self.stage() {
            Some(Stage::Failed(error)) => Some(error.clone()),
            _ => None,
        };
    }

    /// The one that the backend has, else the one that was heard last.
    fn version_of(play: &Play) -> Option<VersionId> {
        let loaded = play.stage.load().map(|load| load.found.version.id);
        loaded.or(play.version.map(|(version, _)| version))
    }

    /// Everything but the list of all queues, which belongs to `queues`.
    fn show_queue(&self, slice: &mut QueueSlice) {
        slice.active = self.entries.id();
        slice.count = self.entries.count();
        slice.current = self
            .entries
            .current()
            .map(|(ordinal, entry)| item(ordinal, entry, self.songs.get(entry.track)));
        slice.place = self.entries.place();
        slice.next = self.next_items();
        slice.after_current_ms = self
            .entries
            .behind()
            .try_fold(0_u64, |total, (_, entry)| {
                // Queue entries keep raw lengths for playback. Apply cached trims only to the total.
                let duration = entry.duration_ms;
                let trim = self.songs.get(entry.track).map(|song| song.trim).unwrap_or_default();
                let end = trim.end_ms.unwrap_or(duration).min(duration);
                let length = end.saturating_sub(trim.start_ms);
                (length > 0).then_some(total + u64::from(length))
            })
            .unwrap_or(0);
        slice.shuffle = self.entries.shuffle();
        slice.repeat = self.entries.repeat();
        slice.revision = self.entries.revision();
    }

    fn next_items(&self) -> Vec<QueueItem> {
        let next = self.entries.behind().take(QueueSlice::NEXT_LIMIT);
        next.map(|(ordinal, entry)| item(ordinal, entry, self.songs.get(entry.track)))
            .collect()
    }

    fn on_screen(&self) -> BTreeSet<TrackId> {
        let current = self.entries.current().map(|(_, entry)| entry.track);
        let next = self
            .entries
            .behind()
            .take(QueueSlice::NEXT_LIMIT)
            .map(|(_, entry)| entry.track);
        current.into_iter().chain(next).collect()
    }

    /// Asks the library for what is missing on the screen.
    pub(super) fn read_songs(&mut self) {
        // A restored queue or an old expansion may predate the scanner's answer. Repair it in one
        // pass when metadata changes, without changing ordinals, queue revision or the seek clock.
        let on_screen = self.on_screen();
        if self.shown != Some((self.entries.version(), self.songs.version()))
            && on_screen.iter().all(|id| self.songs.is_known(*id))
        {
            self.entries.fill_lengths(&self.songs);
        }
        if self.clock.end_ms == 0
            && let Some(play) = &self.play
        {
            self.clock.end_ms = self
                .entries
                .current()
                .filter(|(_, entry)| entry.track == play.track && entry.duration_ms > 0)
                .map(|(_, entry)| entry.duration_ms)
                .or_else(|| {
                    self.songs
                        .get(play.track)
                        .map(|song| song.duration_ms)
                        .filter(|ms| *ms > 0)
                })
                .or_else(|| self.load().map(|load| load.found.track.duration_ms))
                .unwrap_or(0);
        }
        if let Some((round, ids)) = self.songs.begin_reading(&on_screen) {
            self.ask(Question::Songs { round, ids });
        }
        if on_screen.iter().all(|song| self.songs.is_known(*song))
            && let Some(done) = self.brought_back.take()
        {
            self.out.push(Effect::BroughtBack(done));
        }
    }
}
