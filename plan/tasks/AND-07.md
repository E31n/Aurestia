+++
id = "AND-07"
title = "Android lyrics and visualisers"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-03", "LYR-01", "DSP-07"]
resources = ["android/feature-lyrics/", "crates/au-ffi/src/live/", "android/live/"]
requirements = ["R-LYR-02", "R-LYR-03", "R-LYR-04", "R-LYR-05", "R-VIS-01"]
+++

# AND-07 · Android lyrics and visualisers

**Goal:** The same living lyrics as on the desktop.

**Read:** [app](../design/app.md), [08-lyrics](../contracts/08-lyrics.md), [language](../design/language.md)

## Interfaces

Screens for Lyrics and the visualiser in `:feature-lyrics`. `SungLine` and `Spectrum` in `:live`, because the lobby draws them too. `au-ffi::live` gives Kotlin the lyric cursor (`au-lyrics` timing) and the spectrum analyser (`au-dsp`), fed from AND-02's sample tap.

## Tests first

- `words_light_up_on_time`: within 30 ms of the lyric's own time at 40 moments.
- `click_seeks`, `scroll_pauses_following`, `layers_switch`.
- `ruby_over_the_right_characters` with 200 % font size.
- `keeps_screen_on_only_while_visible`.
- Three visualisers: Bars, Ring, Wave.

## Build

- Word fill with a gradient brush; blur with `RenderEffect` from Android 12, fading below.
- Cursor comes from Rust through the bridge once per change, not per frame.

## Verify

```sh
cd android && ./gradlew :live:testDebugUnitTest :feature-lyrics:testDebugUnitTest
```

## Done when

- No dropped frames on a mid-range phone, or measured on the emulator and marked as such.
