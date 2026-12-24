+++
id = "ENG-15"
title = "EQ library and sound profiles per device"
milestone = "M5"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["ENG-09", "LIB-04", "DSP-02"]
resources = ["crates/au-engine/src/handlers/sound/", "crates/au-engine/tests/sound.rs"]
requirements = ["R-DSP-06", "R-DSP-01", "R-DSP-02"]
+++

# ENG-15 · EQ library and sound profiles per device

**Goal:** Plug in the headphones and their sound is there.

**Read:** [04-engine](../contracts/04-engine.md), [03-audio](../contracts/03-audio.md), [05-store](../contracts/05-store.md)

## Interfaces

`SoundIntent`, `SoundSlice`, `Query::Headphones`, and the listener that applies a profile when the output changes.

## Tests first

- `profile_applies_before_the_first_sound` on the new device.
- `unknown_device_uses_default` and offers to make a profile, once.
- `change_while_on_device_saves_to_it`; without a profile it changes the default.
- `holds_eq_gain_quality_volume`.
- `deleted_eq_falls_back` to flat, and the device keeps the rest.
- `import_reads_autoeq_and_equalizer_apo`, and names the line it does not understand.
- `builtin_presets_cannot_be_changed`; saving makes a copy.

## Build

- The device is `PlaybackSlice.output.key`. Cast devices get profiles too, without EQ.

## Verify

```sh
cargo test -p au-engine --locked --test sound
```

## Done when

- Works with fakes.
