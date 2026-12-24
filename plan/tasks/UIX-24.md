+++
id = "UIX-24"
title = "Sound panel"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-02", "DSP-02"]
resources = [
  "ui/au-ui-player/src/sound/",
  "ui/au-ui-player/i18n/en/sound.ftl",
  "ui/au-ui-player/tests/sound.rs",
  "ui/au-ui-player/tests/shots/sound/",
]
requirements = ["R-DSP-01", "R-DSP-02", "R-DSP-03", "R-DSP-04", "R-DSP-05", "R-DSP-06"]
+++

# UIX-24 · Sound panel

**Goal:** Shape the sound by dragging a curve.

**Read:** [10-ui](../contracts/10-ui.md), [03-audio](../contracts/03-audio.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

View for `Sound`, also as a settings page: EQ editor with curve and spectrum behind it, headphone search, saved curves, gain, crossfade, speed, pitch, balance, silence, profile per device.

## Tests first

- `drag_sets_frequency_and_gain`, wheel sets Q, double-click resets; the same by keyboard.
- `curve_equals_filter` within 0.1 dB, through `au_dsp::eq::response`.
- `compare_button` switches the EQ off while held, at equal loudness.
- `clipping_warning` suggests a preamp.
- `headphone_search` through `Query::Headphones`, one press applies.
- `profile_bar` names the current device and what is saved for it.

## Build

- Values are sent at most 30 times a second while dragging.

## Verify

```sh
cargo test -p au-ui-player --locked --test sound
```

## Done when

- Works with `FakeEngine`.
