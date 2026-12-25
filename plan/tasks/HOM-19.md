+++
id = "HOM-19"
title = "Living art: pictures that move and answer"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["HOM-11"]
resources = [
  "crates/au-home/src/react/",
  "crates/au-home/tests/react.rs",
  "ui/au-ui-kit/src/clip/",
  "ui/au-ui-kit/tests/clip.rs",
  "ui/au-ui-home/src/scene/",
  "ui/au-ui-home/tests/living.rs",
  "ui/au-ui-home/tests/shots/living/",
]
requirements = ["R-HOM-11"]
+++

# HOM-19 · Living art: pictures that move and answer

**Goal:** Paste a GIF of your favourite character, touch it, and it answers.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [language](../design/language.md)

## Interfaces

- `au_home::react::{pick(reactions, when: Trigger, at: Option<Point>) -> Option<usize>, Stage}`. `Stage` knows which clip shows now: the loop, one that plays once, or one that lasts. Pure and without a clock of its own; Android uses it too.
- `au_ui_kit::clip::Clip`: `open(path, size) -> Clip`, `resize(size)`, `frame(now) -> Arc<RenderImage>`, `length_ms()`; `size` is the area it is drawn in, in px. GIF, animated WebP and APNG. UIX-26 puts video behind the same type.
- The scene layer shows clip, gesture and text, and sends `HomeIntent::Sound` and `Act` for the rest.

## Tests first

- `smallest_spot_answers`: two spots overlap; next to every spot the reaction without one answers; flipped, scaled and shifted pictures hit the same spots.
- `double_tap_is_one_double_tap`, `hold_is_no_tap`. Where only `Tap` is set, it fires without waiting for a second one.
- `new_touch_replaces_the_clip`; `lasting_clip_comes_and_goes` with `Playing` and `Paused`; then the loop goes on.
- `action_does_not_wait_for_the_clip`, and works with reduced motion while the first frame stands still.
- `frames_are_exact`: every frame and its time for a small GIF, WebP and APNG with transparency, partial frames and each way of clearing the last one. A time of 0 counts as 100 ms.
- `memory_is_bounded`: a GIF of 1 200 × 1 200 with 300 frames plays with less than 60 MB. Scene, hero and a clip of 2 048 px at the same time stay under 64 MiB of decoded frames, and nothing stutters.
- `clips_wait_until_needed`: a lobby with 24 reactions decodes none of them before a touch.
- `broken_clip_keeps_the_loop` and is named at the picture while the lobby is loose.
- `keyboard_and_screen_reader`: the character can be focused, Enter is a tap, and `say` is read out.
- `stops_when_nobody_looks`.

## Build

- Scale each frame to the size it is drawn, then keep it. Decode at most 8 frames ahead, in the background, and none while the clip stands still. All clips share one budget of 64 MiB; when it is short, they look less far ahead. Give each texture back as soon as its frame is over.
- Sound and actions run in the core, so permissions of imported lobbies are checked in one place.

## Verify

```sh
cargo test -p au-home --locked --test react
cargo test -p au-ui-kit --locked --test clip
cargo test -p au-ui-home --locked --test living
```

## Done when

- The example of HOM-10 shows a GIF from a link that reacts to a tap, on Windows and in the browser.
