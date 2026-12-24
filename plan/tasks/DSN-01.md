+++
id = "DSN-01"
title = "Clickable lobby mockup"
milestone = "M0"
size = "M"
role = "developer"
review = "standard"
gate = "owner"
depends = []
resources = ["plan/design/mockup/lobby/", "plan/design/lobby.md"]
requirements = ["R-HOM-01", "R-HOM-04"]
+++

# DSN-01 · Clickable lobby mockup

**Goal:** The owner sees and approves the look and the editing before anyone builds it for real.

**Read:** [lobby](../design/lobby.md), [06-home](../contracts/06-home.md), [language](../design/language.md)

## Tests first

Checked by eye in a browser at 1920 × 1080, 2560 × 1080 and 412 × 915:
- Tiles sit exactly where `golden/layout.json` says (the page prints the largest difference to the console; target 1 px), and keep their blocks while the window is resized.
- Three skins switch live: Signal, Afterglow, Arcade.
- Pasting an image link changes the hero or the scene. A broken link keeps the old one and says why.
- Edit mode: drag, resize, snap with guides, add from the shelf, delete, undo.
- With reduced motion on, nothing moves except fades.

## Build

- One self-contained `index.html`, no build step, using `golden/signal-lobby.json`.
- Tiles show believable, changing data: a song that plays, a carousel, numbers that count.
- The customise sheet works for scene, hero, skin and presets.
- Only original or openly licensed art. Name every source in `mockup/lobby/SOURCES.md`.

## Verify

```sh
python -m http.server 8080 --directory plan/design/mockup/lobby
```

## Done when

- The owner approved it, or their changes are in. Decisions they made are written into `lobby.md`.
