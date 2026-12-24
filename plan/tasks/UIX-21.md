+++
id = "UIX-21"
title = "Queue panel"
milestone = "M1"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02"]
resources = [
  "ui/au-ui-player/src/queue/",
  "ui/au-ui-player/i18n/en/queue.ftl",
  "ui/au-ui-player/tests/queue.rs",
  "ui/au-ui-player/tests/shots/queue/",
]
requirements = ["R-PLY-04", "R-QUE-01"]
+++

# UIX-21 · Queue panel

**Goal:** See and reorder what comes next, and switch between queues.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

View for `Queue`, usable as a page and as a side panel.

## Tests first

- `drag_reorders`: dispatches one `Move` on drop, naming the entry and the one it goes before, and shows the new order at once.
- `pages_follow_the_revision`: only visible pages are asked for again when `revision` changes; a song change alone asks for nothing.
- `queue_moves_on_while_dragging`: the next song starts, or the entry under the pointer disappears; the list settles without a jump.
- `sections`: now playing, next in queue (added by hand), next from the album or playlist.
- `opens_at_current_song`.
- `queue_switcher`: with two or more queues, tabs show name, icon, song and position; switching dispatches `Switch`. With one queue there are no tabs, only "New queue".
- `undo_clear`: clearing offers undo for 8 s.

## Build

- `current` and `next` come from the slice at once, the full list in pages from `Query::Queue`. Built against several queues, so it works unchanged when ENG-02 adds them; other queues can be looked at without switching.

## Verify

```sh
cargo test -p au-ui-player --locked --test queue
```

## Done when

- Works with `FakeEngine` and 10 000 items.
