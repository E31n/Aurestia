+++
id = "SPK-01"
title = "Spike: draw the tilted lobby with stock GPUI"
milestone = "M0"
size = "M"
role = "primary"
review = "deep"
gate = "none"
depends = ["FND-01"]
resources = ["spikes/SPK-01/", "plan/spikes/SPK-01.md"]
requirements = ["R-HOM-01"]
+++

# SPK-01 · Spike: draw the tilted lobby with stock GPUI

**Goal:** Know, with numbers, whether stock GPUI can draw the lobby smoothly and make it look good.

**Read:** [06-home](../contracts/06-home.md), [lobby](../design/lobby.md), [decisions](../decisions.md), [spike reports](../spikes/README.md)

## Tests first

The program prints a pass or fail line for each target after a 20 s run at 1920 × 1080, release build:
- p95 CPU time per frame at most 8 ms with everything moving (pointer parallax, beat pulse, visualiser tile).
- No visible stair steps on slanted edges, and text at 14 px and above is readable (judge from the saved pictures).
- Clicking a tilted panel hits the right one at 50 random points.

## Build

- Load `plan/contracts/golden/signal-lobby.json`. Port the solver from `plan/tools/lobby.py`; compare with `golden/projection.json` at start-up.
- Draw 14 panels, about 200 glyphs as projected outlines, 3 album images of 400 × 400 as strips, one frosted panel, a full-screen scene image and a transparent hero image.
- Measure strip widths of 1, 2 and 4 px. Measure with and without the outline cache.
- Try the same build with 2× display scaling.
- Save pictures to `spikes/SPK-01/shots/`.

## Verify

```sh
cargo run --release --manifest-path spikes/SPK-01/Cargo.toml -- --measure 20
```

## Done when

- `plan/spikes/SPK-01.md` has the numbers, the pictures, the size of the target directory, and says whether ADR-07 stands.
- If it misses: a written proposal for the GPUI patch (which primitive, which four renderers), not the patch.
