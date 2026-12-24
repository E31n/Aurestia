+++
id = "AND-06"
title = "Android player and queue"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-03"]
resources = ["android/feature-player/"]
requirements = ["R-UI-02", "R-NRD-01", "R-PLY-04", "R-QUE-01"]
+++

# AND-06 · Android player and queue

**Goal:** The page people look at most.

**Read:** [app](../design/app.md), [04-engine](../contracts/04-engine.md), [language](../design/language.md)

## Interfaces

Screens for Player (Focus, Lyrics, Queue, Stage, Poster) and Queue, with slots for lyrics and visualiser.

## Tests first

- `layout_swipe_and_memory`.
- `cover_swipe_changes_song` with haptic feedback at the point of no return.
- `queue_drag_and_sections`; `queue_switcher`.
- `nerd_line` as on desktop.
- `seekbar_has_fine_mode`: dragging the finger up slows it down.

## Build

- Shared cover transition from the mini player.

## Verify

```sh
cd android && ./gradlew :feature-player:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.
