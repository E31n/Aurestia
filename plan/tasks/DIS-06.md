+++
id = "DIS-06"
title = "Automix"
milestone = "M7"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["DIS-02", "DIS-05", "DSP-03", "DSP-04"]
resources = [
  "crates/au-analysis/src/automix/",
  "crates/au-analysis/tests/automix.rs",
  "crates/au-dsp/src/automix/",
  "crates/au-audio/src/pipeline/",
  "crates/au-audio/tests/automix.rs",
  "crates/au-engine/src/handlers/automix/",
  "crates/au-engine/tests/automix.rs",
]
requirements = ["R-MIX-01"]
+++

# DIS-06 · Automix

**Goal:** Songs change on the beat, like a patient DJ.

**Read:** [03-audio](../contracts/03-audio.md), [01-core](../contracts/01-core.md), [04-engine](../contracts/04-engine.md)

## Interfaces

`au_analysis::automix::plan(out: &TrackAnalysis, into: &TrackAnalysis) -> Option<MixPlan>`, a mixer that follows `PlayItem.mix`, and the engine stub filled in.

## Tests first

- `beats_line_up` within 20 ms over the whole transition on synthetic drums.
- `tempo_change_is_limited` to 6 % and returns to normal after the mix.
- `falls_back_to_crossfade` when tempo, key or confidence do not fit, or the setting is off.
- `never_cuts_vocals_early`: transitions start after the last lyric line when lyrics are there.
- `albums_in_order_stay_untouched`.
- `queue_change_drops_the_plan`.

## Build

- Swap the bass at the middle of the mix. Prepare the plan 30 s ahead.

## Verify

```sh
cargo test -p au-analysis --locked --test automix
cargo test -p au-audio --locked --test automix --test pipeline --test xfade
cargo test -p au-engine --locked --test automix
```

## Done when

- The owner listened to ten transitions.
