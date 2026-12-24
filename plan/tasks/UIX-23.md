+++
id = "UIX-23"
title = "Visualisers"
milestone = "M3"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-01", "DSP-07"]
resources = [
  "ui/au-ui-player/src/visualizer/",
  "ui/au-ui-player/i18n/en/visualizer.ftl",
  "ui/au-ui-player/tests/visualizer.rs",
  "ui/au-ui-player/tests/shots/visualizer/",
  "ui/au-ui-kit/src/visualizer/",
  "ui/au-ui-kit/tests/visualizer.rs",
  "ui/au-ui-kit/tests/shots/visualizer/",
]
requirements = ["R-VIS-01"]
+++

# UIX-23 · Visualisers

**Goal:** Seven ways to watch music, also fullscreen.

**Read:** [app](../design/app.md), [language](../design/language.md), [03-audio](../contracts/03-audio.md)

## Interfaces

- In the kit, because the lobby draws them too: styles Bars, Mirror, Ring, Burst (segments around a cover), Wave, Strings (five, one per band), Dots, ASCII, Spectrogram as `trait Style`, and `spectrum(style, bars, sensitivity, colors) -> AnyElement`.
- In the player: view for `Visualizer`, also fullscreen.

## Tests first

- `each_style_with_a_fixed_frame`: one picture per style, at full size and at 12 × 8 lobby units.
- `many_share_one_analysis`: three visualisers on screen analyse the sound once per frame.
- `stops_when_paused`: falls to rest, then requests no frames.
- `no_samples_available` shows a calm idle shape.
- `fullscreen_hides_pointer_and_controls` after 2 s.
- `style_switch_with_arrows`.

## Build

- Colours `viz1` to `viz3`, or the skin's.
- Ring closes without a seam: blend the first and last bars.

## Verify

```sh
cargo test -p au-ui-kit --locked --test visualizer
cargo test -p au-ui-player --locked --test visualizer
```

## Done when

- Each style under 3 ms CPU per frame at 1080p.
