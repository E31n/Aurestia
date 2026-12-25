//! Seeded shuffle and its interaction with the play queue.
#![cfg(test)]

use au_contracts::engine::{ItemOrigin, QueueEntry, RepeatMode, ShuffleMode, ShuffleRules};
use au_contracts::ids::{AlbumId, ArtistId, TrackId, UnixMs};
use au_queue::order::{Advance, Queue};
use au_queue::shuffle::order;

const WEEK: UnixMs = 7 * 24 * 60 * 60 * 1_000;

fn songs(count: i64) -> Vec<QueueEntry> {
    (0..count)
        .map(|id| QueueEntry {
            track: TrackId(id),
            artist: None,
            album: None,
            duration_ms: 120_000,
            rating: None,
            last_played_at: None,
            origin: ItemOrigin::Context,
        })
        .collect()
}

fn smart(items: &[QueueEntry], seed: u64) -> Vec<usize> {
    order(items, ShuffleMode::Smart, &ShuffleRules::default(), WEEK, seed)
}

#[test]
fn artist_gap() {
    for artists in [4, 5, 16] {
        let mut items = songs(80);
        for item in &mut items {
            item.artist = Some(ArtistId(item.track.0 % artists));
        }
        for seed in 0..50 {
            let play = smart(&items, seed);
            for (at, &i) in play.iter().enumerate() {
                for &j in &play[at.saturating_sub(3)..at] {
                    assert_ne!(items[i].artist, items[j].artist, "seed {seed}, position {at}");
                }
            }
        }
    }

    let mut items = songs(17);
    for item in &mut items[..8] {
        item.artist = Some(ArtistId(1));
    }
    for seed in 0..50 {
        let positions: Vec<_> = smart(&items, seed)
            .into_iter()
            .enumerate()
            .filter_map(|(at, i)| (i < 8).then_some(at))
            .collect();
        assert_eq!(positions.len(), 8);
        assert!(positions.windows(2).all(|pair| (2..=3).contains(&(pair[1] - pair[0]))));
    }

    let queue = Queue::new(items, 16, ShuffleMode::Smart, RepeatMode::Off, 5);
    let positions: Vec<_> = queue
        .in_play_order()
        .enumerate()
        .filter_map(|(at, slot)| slot.entry.artist.map(|_| at))
        .collect();
    assert_eq!(queue.current().expect("pinned").ordinal, 16);
    assert_eq!(positions.len(), 8);
    assert!(positions.windows(2).all(|pair| (2..=3).contains(&(pair[1] - pair[0]))));

    let mut items = songs(40);
    for song in &mut items {
        song.album = Some(AlbumId(song.track.0 % 2));
    }
    assert!(
        smart(&items, 0)
            .windows(2)
            .all(|w| items[w[0]].album != items[w[1]].album)
    );
}

#[test]
fn albums_mode_keeps_discs_and_order() {
    let mut items = songs(9);
    // Both discs are already in listening order, interleaved with another album and two singles.
    for (song, album) in items.iter_mut().zip([1, 2, 1, 0, 2, 1, 2, 0, 1]) {
        song.album = (album != 0).then_some(AlbumId(album));
    }
    let mut separated = false;
    for seed in 0..50 {
        let play = order(&items, ShuffleMode::Albums, &ShuffleRules::default(), 0, seed);
        assert!(play.windows(4).any(|w| w == [0, 2, 5, 8]));
        assert!(play.windows(3).any(|w| w == [1, 4, 6]));
        separated |= !play.windows(2).any(|w| w == [3, 7] || w == [7, 3]);
    }
    assert!(separated);
}

#[test]
fn recent_songs_come_later() {
    let mut items = songs(100);
    for item in &mut items[..50] {
        item.last_played_at = Some(1);
    }
    for item in &mut items[50..] {
        item.last_played_at = Some(-1);
    }
    let mut recent = 0;
    for seed in 0..1_000 {
        recent += smart(&items, seed)[..25].iter().filter(|&&i| i < 50).count();
    }
    assert!(
        recent > 0 && recent * 3 < 25_000 - recent,
        "{recent} recent songs in 25,000 places"
    );
}

#[test]
fn skip_rules_never_empty_the_queue() {
    let mut items = songs(4);
    items[0].duration_ms = 29_999;
    items[1].rating = Some(2);
    items[2].rating = Some(3);
    items[3].duration_ms = 30_000;
    let rules = ShuffleRules {
        skip_under_s: 30,
        skip_rating_at_most: 2,
        ..ShuffleRules::default()
    };
    for mode in [ShuffleMode::Smart, ShuffleMode::Albums, ShuffleMode::Tracks] {
        let mut play = order(&items, mode, &rules, 0, 0);
        play.sort_unstable();
        assert_eq!(play, [2, 3]);
        assert_eq!(order(&items[..2], mode, &rules, 0, 0).len(), 2);
    }
    let mut queue = Queue::new(items, 0, ShuffleMode::Off, RepeatMode::Off, 1);
    queue.set_rules(rules, 0);
    queue.set_shuffle(ShuffleMode::Smart);
    assert_eq!(queue.current().expect("current").ordinal, 0);
    assert_eq!(queue.in_play_order().len(), 3);
    queue.advance(Advance::Ended);
    let saved: Vec<_> = queue.in_play_order().map(|slot| slot.ordinal).collect();
    let base = queue.in_base_order().cloned().collect();
    let mut restored = Queue::restore(base, &saved, Some(saved[1]), queue.shuffle(), queue.repeat(), 3);
    assert!(
        restored
            .in_play_order()
            .map(|slot| slot.ordinal)
            .eq(saved.iter().copied())
    );
    restored.set_shuffle(ShuffleMode::Off);
    assert_eq!(restored.in_play_order().len(), 4);
    queue.set_rules(ShuffleRules::default(), 1);
    assert_eq!(queue.in_play_order().len(), 4);
    assert!(
        queue
            .in_play_order()
            .take(2)
            .map(|slot| slot.ordinal)
            .eq(saved[..2].iter().copied())
    );
}

#[test]
fn every_song_once() {
    assert!(smart(&[], 0).is_empty());
    let mut items = songs(10_000);
    for item in &mut items {
        item.artist = Some(ArtistId(1));
    }
    for mode in [
        ShuffleMode::Off,
        ShuffleMode::Tracks,
        ShuffleMode::Smart,
        ShuffleMode::Albums,
    ] {
        let draw = || order(&items, mode, &ShuffleRules::default(), WEEK, 10);
        let mut play = draw();
        assert_eq!(play, draw());
        play.sort_unstable();
        assert!(play.into_iter().eq(0..items.len()));
    }
}

#[test]
fn reshuffle_differs() {
    for seed in 0..50 {
        let mut short = Queue::new(songs(3), 0, ShuffleMode::Smart, RepeatMode::All, seed);
        let before: Vec<_> = short.in_play_order().map(|slot| slot.ordinal).collect();
        short.advance(Advance::Ended);
        let last = short.advance(Advance::Ended).expect("last").ordinal;
        let next = short.advance(Advance::Ended).expect("next").ordinal;
        assert_ne!(next, last);
        assert!(!short.in_play_order().map(|slot| slot.ordinal).eq(before));
    }
    let items = songs(20);
    assert_ne!(smart(&items, 1), smart(&items, 2));
    for mode in [ShuffleMode::Smart, ShuffleMode::Tracks, ShuffleMode::Albums] {
        let mut queue = Queue::new(items.clone(), 4, mode, RepeatMode::All, 9);
        for _ in 0..10 {
            let before: Vec<_> = queue.in_play_order().map(|slot| slot.ordinal).collect();
            for _ in 1..items.len() {
                queue.advance(Advance::Ended);
            }
            let last = queue.current().expect("last").entry.track;
            let peek = queue.peek_next().cloned();
            assert_ne!(peek.as_ref().expect("next").entry.track, last);
            assert_eq!(queue.advance(Advance::Ended), peek.as_ref());
            assert_eq!(queue.place(), Some(0));
            assert!(!queue.in_play_order().map(|slot| slot.ordinal).eq(before));
        }
    }
}
