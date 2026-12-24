+++
id = "AND-02"
title = "Playback service"
milestone = "M4"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["AND-01"]
resources = ["android/playback/"]
requirements = ["R-OS-03", "R-PLY-01", "R-PLY-02", "R-VIS-01"]
+++

# AND-02 · Playback service

**Goal:** Music keeps playing with the screen off, and every button on every headset works.

**Read:** [03-audio](../contracts/03-audio.md), [spike reports](../spikes/README.md), [decisions](../decisions.md)

## Interfaces

`ExoAudioBackend : AudioBackend` and `AurestiaPlaybackService : MediaSessionService`.

## Tests first

With Media3's test utilities:
- `contract_suite`: the behaviour tests of AUD-03 that apply (tokens, preload, `Advanced`, loop, seek, `heard_ms` within 100 ms), run against ExoPlayer.
- `gapless_two_files`.
- `focus_and_noisy`: a call pauses and resumes; unplugging pauses; a notification lowers the volume.
- `session_buttons_become_intents`, including like as a custom button.
- `service_stops_itself` 10 minutes after pausing, and comes back from the notification.
- `short_sounds` over the music, without taking the audio focus.
- `tap_delivers_samples` through an audio processor while the visualiser is visible, and costs nothing otherwise.

## Build

- Follow ADR-12 as confirmed by SPK-05. If the Rust engine won, wrap it in `SimpleBasePlayer` here and keep the same tests.
- Streams use the core's `resolve` result; seeking uses ranges with a 30 s buffer.
- Foreground service type `mediaPlayback`, notification permission asked at the first play.

## Verify

```sh
cd android && ./gradlew :playback:testDebugUnitTest :playback:connectedDebugAndroidTest
```

## Done when

- An hour with the screen off on a real phone, without a stop. If no phone is there, say so.
