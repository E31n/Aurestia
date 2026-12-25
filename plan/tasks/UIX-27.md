+++
id = "UIX-27"
title = "The calm look: frosted frame and simple player"
milestone = "M2"
size = "L"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-03", "UIX-20", "UIX-21"]
resources = [
  "ui/au-ui-kit/src/backdrop/",
  "ui/au-ui-kit/src/lib.rs",
  "ui/au-ui-kit/src/theme.rs",
  "ui/au-ui-kit/src/controls/",
  "ui/au-ui-kit/examples/gallery/",
  "ui/au-ui-kit/tests/kit.rs",
  "ui/au-ui-kit/tests/backdrop.rs",
  "ui/au-ui-kit/tests/shots/backdrop/",
  "ui/au-ui-kit/tests/shots/gallery-black.png",
  "ui/au-ui-kit/tests/shots/gallery-dark.png",
  "ui/au-ui-kit/tests/shots/gallery-light.png",
  "ui/au-ui-shell/src/window/",
  "ui/au-ui-shell/src/nav/",
  "ui/au-ui-shell/src/player_bar/",
  "ui/au-ui-shell/tests/shell.rs",
  "ui/au-ui-shell/tests/shots/shell/",
  "ui/au-ui-player/src/now_playing/",
  "ui/au-ui-player/src/queue/",
  "ui/au-ui-player/i18n/en/now_playing.ftl",
  "ui/au-ui-player/i18n/en/queue.ftl",
  "ui/au-ui-player/tests/now_playing.rs",
  "ui/au-ui-player/tests/queue.rs",
  "ui/au-ui-player/tests/shots/now_playing/",
  "ui/au-ui-player/tests/shots/queue/",
]
requirements = ["R-UI-01", "R-UI-02"]
+++

# UIX-27 · The calm look: frosted frame and simple player

**Goal:** The app looks like the approved mockup: quiet, coloured by the album, with frosted panels.

**Read:** [10-ui](../contracts/10-ui.md), [language](../design/language.md), [app](../design/app.md), and the mockup in [design/mockup/player](../design/mockup/player/index.html): it decides every size, distance and state.

## Interfaces

`au_ui_kit::backdrop`: one shared blurred cover for the whole window, `veil()` for a page, `frosted(level)` for a sheet that shows the part of the picture behind itself.

## Tests first

- `blur_is_smooth_and_wide`: no step between neighbouring pixels above 2 of 255 for a cover with two hard halves.
- `text_reads_on_the_worst_spot`: for a white, a black, a red-green and a grey cover `inkMuted` keeps 4.5:1 under `veil`, in light and dark.
- `one_blur_per_cover`: many sheets and many frames cost one blur; the picture before is let go.
- `sheet_shows_what_is_behind_it`: a sheet that moves, or a window that changes size, keeps the picture in place.
- `player_is_simple`: cover, title, artist, seek bar, five buttons, like, volume, lyrics, queue, more; everything else is behind "More".
- `lyrics_and_queue_open_beside_the_cover`, by mouse and by key, and the choice is restored.
- Pictures at 1280 x 800 and 420 x 800, light and dark, album colours and neutral, playing, paused, loading and nothing playing.

## Build

- The player opens from the player bar; the rail stays Lobby, Library, Playlists, Search, Mixes, Downloads, Sources.
- The play button is round when paused and a rounded square while playing.
- Colours glide in 400 ms, once for the whole window. With reduced motion they change at once.
- The five layouts of UIX-20 become one page with panels. What the user may show or hide stays, under "Customise".
- Lists stay quieter than the player: almost plain `background`, no picture to be seen.

## Verify

```sh
cargo test -p au-ui-kit --locked
cargo test -p au-ui-shell --locked --test shell
cargo test -p au-ui-player --locked
```

## Done when

- The owner has seen the pictures next to the mockup.
