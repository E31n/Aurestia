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
interface CoreClient { val playback: StateFlow<PlaybackSlice>; val queue: StateFlow<QueueSlice> /* one per slice */; fun frame(instance: String): StateFlow<WidgetFrame>; val notices: StateFlow<List<Waiting<Notice>>>; val requests: StateFlow<List<Waiting<UiRequest>>>; fun done(what: Waiting<*>); fun dispatch(intent: Intent); suspend fun query(q: Query): QueryResult; fun monoMs(): Long }
class Core(context: Context, audio: AudioBackend, platform: Platform) : CoreClient
class Waiting<T>(val id: Long, val value: T)    // stays in its list until a screen calls `done`; the wrapper gives the id
class FakeCore : CoreClient                    // in :testing, with setters and a list of received intents
```

## Tests first

- Rust: `every_contract_type_crosses`: the samples from FND-03 go to Kotlin and back unchanged.
- Kotlin: `slice_updates_are_conflated`: 1 000 fast updates never queue up; the last one arrives.
- `query_cancel_cancels_rust`.
- `turning_the_phone_loses_nothing`: requests and notices sent before the first screen and during a turn arrive once, also when the screen is ended in the moment between taking one and showing it: without `done` the next screen gets it again. `done` twice is harmless, and at most 16 of each wait. Tiles show their last frame at once, never an empty one.
- `process_death_and_return`: a new `Core` on the same folder continues; two at once are refused.
- `errors_become_exceptions_with_codes`.
- On a device: `a_secure_address_answers`: a request to a test server with a certificate Android knows, and one with a certificate it does not know, which ends as `Certificate` with the fingerprint and not in a crash.

## Build

- Types cross as JSON text (ADR-31, numbers in SPK-05). Contracts stay free of UniFFI, Kotlin's types are generated and not written by hand, and a test fails when a field is missing.
- One `Core` lives in the `Application`, not in an activity. It takes notices and requests from Rust and keeps each one until `done`; a Kotlin channel can lose one when it is cancelled.
- `Playhead` in Kotlin works like the one of the kit (UIX-01): time between slices, and the chosen time after a seek.
- Kotlin's player is wrapped in `au-ffi`: calls go down, events are pushed up and get their `at_mono_ms` there.
- `cargo-ndk` for `arm64-v8a` and `x86_64`, called from Gradle; release strips symbols and keeps them as an artefact.
- Android's certificate check runs in Kotlin. `Core` hands the application context to `rustls_platform_verifier::android` before the engine starts; without that the first secure request panics. Its Kotlin part comes through Gradle, from the Maven repository its [README](https://github.com/rustls/rustls-platform-verifier#android) names, in the version `Cargo.lock` has, and R8 must keep `org.rustls.platformverifier`.
- `compose::android`, first version: store, session, local folders, `DiskFiles`. AND-13 completes it.
- Database and logs in `noBackupFilesDir`. Kotlin implements `Platform`: folders, secrets through the Android Keystore, network (stub until AND-12), battery, time zone.

## Verify

```sh
cargo test -p au-ffi --locked
cd android && ./gradlew :core-bridge:testDebugUnitTest
```

## Done when

- Other modules depend on `CoreClient` only and test with `FakeCore`.
