+++
id = "ENG-05"
title = "Playback and queue handlers"
milestone = "M1"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["ENG-04", "ENG-01"]
resources = [
  "crates/au-engine/src/handlers/playback/",
  "crates/au-engine/src/handlers/queue/",
  "crates/au-engine/tests/playback.rs",
]
requirements = ["R-PLY-01", "R-PLY-04", "R-LIB-05"]
+++

# ENG-05 · Playback and queue handlers

**Goal:** Pressing play plays, whatever happens underneath.

**Read:** [04-engine](../contracts/04-engine.md), [03-audio](../contracts/03-audio.md), [architecture](../architecture.md)

## Interfaces

Handlers for `PlaybackIntent` and `QueueIntent` (single queue for now), the `PlaybackSlice` and `QueueSlice` publishers, `Query::Queue`, and the events `PlayStarted`, `PlayEnded`, `QueueEnded`, `StreamStored`. Songs come from the `Library` trait of the contract; use a fake here, ENG-07 brings the real one.

## Tests first

With `FakeAudio`, `FakeProvider`, `FakeRuntime`:
- `plays_and_preloads`: after `Loaded`, the next track is resolved and preloaded; on `Advanced` the queue moves and preloads again.
- `output_lost_pauses`: `OutputLost` pauses with a notice and does not start on another device.
- `offline_mid_track_pauses_then_recovers`: buffering for 10 s pauses with a notice; when the source is back, it resumes at the same position.
- `bad_version_falls_back`: the first version fails, the second plays, no skip.
- `three_failures_stop`.
- `previous_rule`: under 3 s goes back, later restarts.
- `rapid_next_only_loads_last`: 20 quick `Next` calls load the final track once.
- `old_positions_after_a_seek_are_ignored`: the time never jumps back, also with ten seeks in a row.
- `failed_preload_is_replaced_in_time`: the next version, or the next song, is ready before the current one ends. The playing song notices nothing, and it does not count towards the three failures.
- `speed_change_keeps_the_time`: the slice with a new speed also has a new position and moment, so the shown time does not jump.
- `seek_is_acknowledged`: the slice names the newest `SeekTo` it contains, also when several waiting ones became one.
- `gone_entry_changes_nothing`: moving or removing an ordinal that has left the queue gives a notice. `next_song_keeps_the_revision`.
- `heard_time_is_song_time`: at half speed, 60 s of listening are 30 s heard. Skipped silence, seeks and pauses do not count, and the last quarter second before `Advanced` does.
- `song_nobody_has_is_skipped`: a track without versions gives a notice, not a panic.
- `every_play_ends_once`: `PlayEnded` carries the time really heard. Repeating a song is a new play, seeking back is not.
- `sorted_list_plays_from_the_clicked_song`: `List` with `Start::Song` plays the whole list in that order, also when a scan added songs meanwhile.
- `queue_pages`: `Query::Queue` answers in play order, with the revision the slice shows.
- `expired_address_is_resolved_again`: a stream that fails after its `expires_at`, for example when it was paused over night, is resolved anew and loaded at the same position. That is no failure.

## Build

- A state machine with explicit states; every transition logged at debug level.
- `heard_ms` adds up, from one `Position` to the next, how far the song went, but never more than the time that passed times the speed. No new event is needed for it.
- Position in the slice at most 4 times a second. Seeking updates it at once, before the backend confirms.
- Which intents belong here, and which stubs to ask (`policy::choose`, `handlers::downloads::local`, `handlers::automix::plan`, `handlers::discovery`), is in the table "Inside `au-engine`".
- Not here: persistence (ENG-06), quality choice (ENG-09), several queues (ENG-02), timers and loops (ENG-14).

## Verify

```sh
cargo test -p au-engine --locked --test playback
```

## Done when

- A random test of 5 000 intents and audio events never reaches an impossible state.
