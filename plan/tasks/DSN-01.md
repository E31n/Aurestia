+++
id = "DSN-01"
title = "Clickable lobby mockup"
milestone = "M0"
size = "M"
role = "primary"
review = "standard"
gate = "owner"
depends = []
resources = ["plan/design/mockup/", "plan/design/lobby.md"]
requirements = ["R-HOM-01"]
+++

# DSN-01 · Clickable lobby mockup

**Goal:** The owner sees and approves the look before anyone builds it for real.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [language](../design/language.md)

## Tests first

Checked by eye in a browser at 1920 × 1080, 2560 × 1080 and 412 × 915:
- Panels follow the pointer within 3 degrees and never re-layout.
- Three skins switch live: Signal, Afterglow, Arcade.
- Pasting an image link changes the hero. A broken link keeps the old one and says why.
- With reduced motion on, nothing moves except fades.

## Build

- One self-contained `index.html`, no build step, using `golden/signal-lobby.json` and CSS 3D transforms. Compare panel corners with `golden/projection.json` in the page and print the largest difference to the console (target 1 px).
- Real content: invented songs, a working progress ring, a lyric bubble that changes line, a news carousel.
- Show edit mode with drag and resize for at least one group, and the customise sheet as a static panel.
- Only original or openly licensed art. Name every source in `mockup/SOURCES.md`.

## Verify

```sh
python -m http.server 8080 --directory plan/design/mockup
```

## Done when

- The owner approved it, or their changes are in. Decisions they made are written into `lobby.md`.
