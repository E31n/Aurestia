+++
id = "AND-04"
title = "Android app shell"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-03"]
resources = ["android/app/"]
requirements = ["R-PLY-04"]
+++

# AND-04 · Android app shell

**Goal:** One activity, bottom navigation, a mini player that grows into the full one.

**Read:** [app](../design/app.md), [language](../design/language.md), [10-ui](../contracts/10-ui.md)

## Interfaces

`AppScaffold` with a screen registry like the desktop one: feature modules register routes, the app knows none of them.

## Tests first

- `registry_and_fallback`.
- `requests_are_carried_out`: a `UiRequest` opens a page, a link (after asking) or the app. A command the phone does not have says so.
- `mini_player_expands_with_the_finger` and can be let go half way.
- `rotation_and_process_death_keep_the_place`.
- `opens_audio_files_and_links` from other apps.
- `edge_to_edge` with both navigation styles and a camera cut-out.

## Build

- Navigation3. Splash screen until the first slice is there.

## Verify

```sh
cd android && ./gradlew :app:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.
