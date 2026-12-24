+++
id = "AND-01"
title = "Rust core inside the Android app"
milestone = "M4"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-06", "SPK-05", "ENG-06"]
resources = ["crates/au-ffi/", "android/core-bridge/", "android/testing/", "crates/au-engine/src/compose/android.rs"]
requirements = ["R-Q-01"]
+++

# AND-01 · Rust core inside the Android app

**Goal:** Kotlin sees the same intents, slices and queries as every other screen, as ordinary flows.

**Read:** [04-engine](../contracts/04-engine.md), [architecture](../architecture.md), [03-audio](../contracts/03-audio.md)

## Interfaces

```kotlin
interface CoreClient { val playback: StateFlow<PlaybackSlice>; val queue: StateFlow<QueueSlice> /* one per slice */; val notices: SharedFlow<Notice>; val requests: SharedFlow<UiRequest>; fun dispatch(intent: Intent); suspend fun query(q: Query): QueryResult }
class Core(context: Context, audio: AudioBackend, platform: Platform) : CoreClient
class FakeCore : CoreClient                    // in :testing, with setters and a list of received intents
```

## Tests first

- Rust: `every_contract_type_crosses`: the samples from FND-03 go to Kotlin and back unchanged.
- Kotlin: `slice_updates_are_conflated`: 1 000 fast updates never queue up; the last one arrives.
- `query_cancel_cancels_rust`.
- `process_death_and_return`: a new `Core` on the same folder continues; two at once are refused.
- `errors_become_exceptions_with_codes`.

## Build

- The way types cross is the one SPK-05 chose (typed bindings or JSON text). Either way contracts stay free of UniFFI, Kotlin's types are generated and not written by hand, and a test fails when a field is missing.
- Kotlin's player is wrapped in `au-ffi`: calls go down, events are pushed up and get their `at_mono_ms` there.
- `cargo-ndk` for `arm64-v8a` and `x86_64`, called from Gradle; release strips symbols and keeps them as an artefact.
- `compose::android`, first version: store, session, local folders, `DiskFiles`. AND-13 completes it.
- Database and logs in `noBackupFilesDir`. Kotlin implements `Platform`: folders, secrets through the Android Keystore, network (stub until AND-12), battery, time zone.

## Verify

```sh
cargo test -p au-ffi --locked
cd android && ./gradlew :core-bridge:testDebugUnitTest
```

## Done when

- Other modules depend on `CoreClient` only and test with `FakeCore`.
