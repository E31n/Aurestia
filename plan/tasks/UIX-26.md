+++
id = "UIX-26"
title = "Video canvas"
milestone = "M7"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["HOM-19", "UIX-20", "ENG-07", "UIX-27"]
resources = [
  "ui/au-ui-kit/src/clip/",
  "ui/au-ui-kit/src/video/",
  "ui/au-ui-kit/tests/video.rs",
  "ui/au-ui-home/src/scene/",
  "ui/au-ui-player/src/now_playing/",
  "crates/au-engine/src/query/canvas/",
  "crates/au-engine/tests/canvas.rs",
]
requirements = ["R-CNV-01"]
+++

# UIX-26 · Video canvas

**Goal:** The user's own looping clips behind Now Playing or the lobby.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [decisions](../decisions.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`Clip::open` (HOM-19) also takes MP4 and WebM, for living art, the lobby scene and the Poster layout; `Query::Canvas` answered.

## Tests first

- `finds_canvas_next_to_the_album`: `canvas.mp4`, `canvas.webm`, `cover.webp`; a song's own file wins over the album's.
- `loops_without_a_jump`.
- `stops_when_hidden`, and with reduced motion shows the first frame.
- `broken_file_falls_back_to_the_cover`.
- `memory_is_bounded`: under 60 MB for 720p.

## Build

- Files from the user's own folders only. Never fetched from a service.
- Compare `gpui-video-player` (GStreamer) with the system's own decoders before choosing. Animated WebP and GIF already work as pictures.

## Verify

```sh
cargo test -p au-ui-kit --locked --test video
cargo test -p au-engine --locked --test canvas
cargo test -p au-ui-home --locked --test scene
```

## Done when

- 720p at 30 fps uses under 5 % CPU on the owner's PC, or the reason is written down.
