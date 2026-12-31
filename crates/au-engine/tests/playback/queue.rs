//! The queue: what comes when, and what the screens see of it.

use au_contracts::audio::AudioEvent;
use au_contracts::engine::{
    EngineApi, PlayStatus, PlayTarget, PlaybackIntent, Query, QueryResult, QueueIntent, QueuePage, RepeatMode,
    ShuffleMode, Start, TrackFilter, TrackSort,
};
use au_contracts::error::ErrorCode;
use au_contracts::ids::{AlbumId, QueueId, TrackId};

use crate::shelf::{LENGTH_MS, song, tracks};
use crate::world::{NOTHING, World};

fn page(world: &World, offset: u32, limit: u32) -> QueuePage {
    let query = Query::Queue {
        queue: None,
        offset,
        limit,
    };
    match world.rt.block_on(world.engine.query(query)) {
        Ok(QueryResult::Queue(page)) => page,
        other => panic!("{other:?}"),
    }
}

fn songs(page: &QueuePage) -> Vec<i64> {
    page.items.iter().map(|item| item.track.0).collect()
}

#[test]
fn bookmark_loads_at_saved_time_and_seeks_in_place_on_the_current_song() {
    let world = World::new();
    world.play([1, 2, 3]);
    world.asked();
    let bookmark = |id, ms| QueueIntent::Play {
        what: tracks([id]),
        start: Start::Bookmark { ms },
        shuffle: None,
    };
    world.change(bookmark(1, 12_345));
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 12_345));
    assert_eq!(world.next(), [2, 3]);
    world.asked();

    world.press(PlaybackIntent::Pause);
    world.change(bookmark(1, 30_000));
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 30_000));
    assert_eq!(world.next(), [2, 3]);

    world.change(bookmark(2, 47_025));
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 47_025));
    assert!(world.asked().iter().any(|call| call == "load 2a at 47025"));
    world.wait(1_000);
    assert_eq!(world.position(), 48_025);
}

#[test]
fn a_measured_preload_updates_every_queue_occurrence_without_moving_it() {
    let world = World::new();
    world.shelf.edit(2, |track| track.duration_ms = 0);
    world.play([1, 2, 2]);
    assert_eq!(world.queue().after_current_ms, 0);
    let revision = world.queue().revision;
    world.hear(AudioEvent::Loaded {
        token: world.next_token(),
        format: song(2).versions[0].format,
        duration_ms: 215_000,
    });

    let queue = world.queue();
    assert_eq!(queue.revision, revision);
    assert_eq!(queue.after_current_ms, 430_000);
    assert_eq!(queue.next, page(&world, 1, 2).items);
    assert!(queue.next.iter().all(|item| item.duration_ms == 215_000));
    world.finish();
    assert_eq!(world.now().duration_ms, 215_000);
    assert_eq!(world.queue().current.as_ref().unwrap().duration_ms, 215_000);
    assert_eq!(world.queue().after_current_ms, 215_000);
}

#[test]
fn an_unknown_length_beyond_the_preview_suppresses_the_whole_total() {
    let world = World::of(52);
    world.shelf.edit(52, |track| track.duration_ms = 0);
    world.play(1..=52);
    let queue = world.queue();
    assert_eq!(queue.next.len(), 50);
    assert!(queue.next.iter().all(|item| item.duration_ms == LENGTH_MS));
    assert_eq!(queue.after_current_ms, 0);
}

#[test]
fn queue_time_applies_known_trims_once_per_occurrence_even_beyond_the_preview() {
    let world = World::of(51);
    world.shelf.edit(2, |track| {
        track.trim.start_ms = 10_000;
        track.trim.end_ms = Some(160_000);
    });
    world.play((1..=51).chain([2]));
    let queue = world.queue();
    assert_eq!(queue.next[0].duration_ms, LENGTH_MS);
    assert_eq!(queue.after_current_ms, 49 * u64::from(LENGTH_MS) + 2 * 150_000);
}

#[test]
fn queue_pages() {
    let world = World::of(600);
    world.change(QueueIntent::Play {
        what: tracks(1..=600),
        start: Start::First,
        shuffle: Some(ShuffleMode::Tracks),
    });
    world.press(PlaybackIntent::Next);
    let slice = world.queue();
    let (first, second) = (page(&world, 0, 9_999), page(&world, 500, 500));
    assert_eq!(
        (first.items.len(), first.total, first.offset),
        (500, 600, 0),
        "never more"
    );
    assert_eq!((second.items.len(), second.total, second.offset), (100, 600, 500));
    assert_eq!((first.revision, second.revision), (slice.revision, slice.revision));

    // The slice shows the same: the current entry, and the next fifty.
    assert_eq!((slice.place, slice.count, slice.next.len()), (Some(1), 600, 50));
    assert_eq!(Some(&first.items[1]), slice.current.as_ref());
    assert_eq!(first.items[2..52], slice.next[..]);
    assert_eq!(slice.after_current_ms, 598 * u64::from(LENGTH_MS));
    let item = &first.items[1];
    assert_eq!(item.title, format!("Song {}", item.track.0));
    assert_eq!(item.artist, "Nova Kei, Mira");

    let mut all = songs(&first);
    all.extend(songs(&second));
    assert!(!all.is_sorted(), "shuffled");
    all.sort_unstable();
    assert_eq!(all, (1..=600).collect::<Vec<i64>>());

    let of_another = Query::Queue {
        queue: Some(QueueId(9)),
        offset: 0,
        limit: 10,
    };
    let answer = world.rt.block_on(world.engine.query(of_another));
    assert_eq!(answer.unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn sorted_list_plays_from_the_clicked_song() {
    let world = World::of(12);
    // The user sees the songs by title and clicks on the twelfth. A scan has just put one more in front of it.
    world.shelf.put(song(100));
    world.change(QueueIntent::Play {
        what: PlayTarget::List {
            filter: TrackFilter::All,
            sort: TrackSort::default(),
        },
        start: Start::Song { id: TrackId(12) },
        shuffle: None,
    });
    assert_eq!(world.stands(), (PlayStatus::Playing, 12, 0));
    assert_eq!(
        songs(&page(&world, 0, 50)),
        [1, 10, 100, 11, 12, 2, 3, 4, 5, 6, 7, 8, 9]
    );
    assert_eq!(world.queue().place, Some(4));
    world.finish();
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));

    // The place counts when a list has the same song twice.
    world.change(QueueIntent::Play {
        what: tracks([7, 8, 7, 9]),
        start: Start::Place { index: 2 },
        shuffle: None,
    });
    assert_eq!(
        (world.stands().1, world.queue().place, world.next()),
        (7, Some(2), vec![9])
    );
}

#[test]
fn gone_entry_changes_nothing() {
    let world = World::new();
    world.play([1, 2, 3, 4]);
    let queue = world.queue().active;
    world.change(QueueIntent::Remove {
        queue,
        ordinals: vec![1],
    });
    assert_eq!(world.next(), [3, 4]);
    world.asked();
    let before = world.queue();
    let to_the_end = |ordinal| QueueIntent::Move {
        queue,
        ordinal,
        before: None,
    };
    for intent in [
        QueueIntent::Remove {
            queue,
            ordinals: vec![1],
        },
        QueueIntent::Remove {
            queue,
            ordinals: vec![2, 1],
        },
        to_the_end(1),
        to_the_end(77),
        QueueIntent::Move {
            queue,
            ordinal: 2,
            before: Some(1),
        },
        QueueIntent::JumpTo { queue, ordinal: 1 },
    ] {
        let what = format!("{intent:?}");
        world.change(intent);
        assert_eq!(world.notices(), ["queue.changed"], "{what}");
        assert_eq!(world.queue(), before, "{what}");
    }

    // Meant for a queue that does not play any more. An ordinal of that one means nothing here.
    let queue = QueueId(9);
    for intent in [
        QueueIntent::Remove {
            queue,
            ordinals: vec![0],
        },
        QueueIntent::JumpTo { queue, ordinal: 2 },
        QueueIntent::Clear { queue },
    ] {
        world.change(intent);
    }
    assert_eq!(world.queue(), before);
    assert_eq!((world.notices().len(), world.asked().len()), (0, 0));
}

/// Whoever still holds the name of an old entry must not hit a new one with it.
#[test]
fn names_are_never_used_again() {
    let world = World::new();
    world.play([1, 2]);
    world.play([3, 4]);
    let queue = world.queue().active;
    let names = |world: &World| -> Vec<u32> { page(world, 0, 50).items.iter().map(|item| item.ordinal).collect() };
    assert_eq!(names(&world), [2, 3]);
    world.change(QueueIntent::Remove {
        queue,
        ordinals: vec![3],
    });
    world.change(QueueIntent::Append { what: tracks([5]) });
    assert_eq!(names(&world), [2, 4]);
    world.change(QueueIntent::Remove {
        queue,
        ordinals: vec![0],
    });
    assert_eq!(world.notices(), ["queue.changed"]);
    world.change(QueueIntent::Clear { queue });
    world.change(QueueIntent::Append { what: tracks([6]) });
    assert_eq!(names(&world), [5]);
}

#[test]
fn next_song_keeps_the_revision() {
    let world = World::new();
    world.play([1, 2, 3, 4]);
    let revision = world.queue().revision;
    world.finish();
    world.press(PlaybackIntent::Next);
    world.press(PlaybackIntent::Previous);
    world.change(QueueIntent::SetRepeat { mode: RepeatMode::All });
    assert_eq!(
        (world.queue().revision, world.queue().repeat),
        (revision, RepeatMode::All)
    );

    let queue = world.queue().active;
    world.change(QueueIntent::Append { what: tracks([5]) });
    assert_eq!(world.queue().revision, revision + 1);
    world.change(QueueIntent::Move {
        queue,
        ordinal: 4,
        before: Some(0),
    });
    assert_eq!(world.queue().revision, revision + 2);
    world.change(QueueIntent::Remove {
        queue,
        ordinals: vec![0],
    });
    assert_eq!(world.queue().revision, revision + 3);
    assert_eq!(songs(&page(&world, 0, 50)), [5, 2, 3, 4]);
}

#[test]
fn a_new_order_prepares_another_song() {
    let world = World::new();
    world.play([1, 2, 3]);
    let queue = world.queue().active;
    world.asked();
    world.change(QueueIntent::PlayNext { what: tracks([9]) });
    assert_eq!(world.asked(), ["next nothing", "next 9a"]);
    world.change(QueueIntent::Move {
        queue,
        ordinal: 2,
        before: Some(3),
    });
    assert_eq!(world.asked(), ["next nothing", "next 3a"]);
    world.change(QueueIntent::SetRepeat { mode: RepeatMode::One });
    assert_eq!(world.asked(), ["next nothing", "next 1a"]);
    world.change(QueueIntent::JumpTo { queue, ordinal: 1 });
    assert_eq!(world.asked(), ["next nothing", "stop", "load 2a at 0", "next 2a"]);
    assert_eq!(world.stands(), (PlayStatus::Playing, 2, 0));
}

#[test]
fn one_after_the_other_also_when_it_takes_long() {
    let world = World::new();
    world.shelf.needs(1_000);
    world.play([1, 2, 3, 4]);
    world.shelf.needs(0);
    world.change(QueueIntent::PlayNext { what: tracks([9]) });
    world.press(PlaybackIntent::Next);
    assert_eq!(world.stands(), (PlayStatus::Idle, 0, 0));
    world.wait(1_000);
    assert_eq!(world.stands(), (PlayStatus::Playing, 9, 0));
    assert_eq!(world.next(), [2, 3, 4]);

    // Who presses pause does not have to wait for a slow server, and does not mean only the old song.
    world.shelf.needs(1_000);
    world.play([5, 6]);
    world.press(PlaybackIntent::Pause);
    assert_eq!(world.stands(), (PlayStatus::Paused, 9, 0));
    world.wait(1_000);
    assert_eq!(world.stands(), (PlayStatus::Paused, 5, 0));
    world.press(PlaybackIntent::Play);
    assert_eq!(world.stands(), (PlayStatus::Playing, 5, 0));
}

#[test]
fn play_also_means_songs_that_are_on_their_way() {
    let world = World::new();
    world.shelf.needs(1_000);
    world.change(QueueIntent::Append { what: tracks([1, 2]) });
    world.press(PlaybackIntent::Play);
    assert_eq!(world.notices(), NOTHING);
    world.wait(1_000);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0));

    // Without it, they only lie there.
    let world = World::new();
    world.change(QueueIntent::Append { what: tracks([1, 2]) });
    assert_eq!(world.stands(), (PlayStatus::Idle, 1, 0));
    assert_eq!(world.asked(), NOTHING);
}

#[test]
fn what_cannot_be_found_changes_nothing() {
    let world = World::new();
    world.play([1, 2]);
    world.asked();
    let before = world.queue();
    let play = |what| QueueIntent::Play {
        what,
        start: Start::First,
        shuffle: None,
    };
    world.change(play(PlayTarget::Liked));
    assert_eq!(world.notices(), ["queue.nothing-to-play"]);
    world.change(play(PlayTarget::Album(AlbumId(1))));
    assert_eq!(world.notices(), ["spine.not-found"]);
    assert_eq!(world.queue(), before);
    assert_eq!(world.asked(), NOTHING);
    assert_eq!(world.stands(), (PlayStatus::Playing, 1, 0));
}
