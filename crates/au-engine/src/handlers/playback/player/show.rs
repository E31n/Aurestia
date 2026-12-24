//! What the screens see: the two slices, and the songs that are needed for them.

use std::collections::BTreeSet;

use au_contracts::engine::{PlaybackSlice, QueueItem, QueueSlice};
use au_contracts::ids::TrackId;

use super::Player;
use super::play::{Play, Stage};
use crate::handlers::playback::message::{Effect, Question};
use crate::handlers::queue::item;
use crate::spine::Publishers;

/// `QueueSlice::next` holds no more.
const MOST_NEXT: usize = 50;

impl Player {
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

    /// Everything but the loop, the sleep timer and the stop after this song: those belong to `practice`.
    fn show_playback(&self, slice: &mut PlaybackSlice) {
        let play = self.play.as_ref();
        let load = self.load();
        slice.status = self.status();
        slice.play = self.last_play;
        slice.track = play.and_then(|play| self.songs.get(play.track)).cloned();
        slice.version = play.and_then(|play| self.version_of(play));
        slice.format = load.map(|load| load.format);
        slice.position_ms = self.clock.ms;
        slice.at_mono_ms = self.clock.at_mono_ms;
        slice.seek_sequence = self.seek_sequence;
        slice.duration_ms = self.clock.end_ms;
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
    fn version_of(&self, play: &Play) -> Option<au_contracts::ids::VersionId> {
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
            .map(|(_, entry)| u64::from(entry.duration_ms))
            .sum();
        slice.shuffle = self.entries.shuffle();
        slice.repeat = self.entries.repeat();
        slice.revision = self.entries.revision();
    }

    fn next_items(&self) -> Vec<QueueItem> {
        let next = self.entries.behind().take(MOST_NEXT);
        next.map(|(ordinal, entry)| item(ordinal, entry, self.songs.get(entry.track)))
            .collect()
    }

    fn on_screen(&self) -> BTreeSet<TrackId> {
        let current = self.entries.current().map(|(_, entry)| entry.track);
        let next = self.entries.behind().take(MOST_NEXT).map(|(_, entry)| entry.track);
        current.into_iter().chain(next).collect()
    }

    /// Asks the library for what is missing on the screen.
    pub(super) fn read_songs(&mut self) {
        let on_screen = self.on_screen();
        if let Some((round, ids)) = self.songs.to_read(&on_screen) {
            self.ask(Question::Songs { round, ids });
        }
        if on_screen.iter().all(|song| self.songs.is_known(*song))
            && let Some(done) = self.brought_back.take()
        {
            self.out.push(Effect::BroughtBack(done));
        }
    }
}
