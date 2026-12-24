+++
id = "DSN-02"
title = "Clickable mockup of tile settings and widget builder"
milestone = "M0"
size = "M"
role = "developer"
review = "standard"
gate = "owner"
depends = ["DSN-01"]
resources = ["plan/design/mockup/builder/"]
requirements = ["R-HOM-08", "R-HOM-09", "R-HOM-10"]
+++

# DSN-02 · Clickable mockup of tile settings and widget builder

**Goal:** Find out whether people can build their own widget without help, while changing it is still cheap.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [language](../design/language.md), [app](../design/app.md)

## Tests first

Four tasks, tried by the owner and, if possible, two other people without any explanation:
- "Make this tile show your favourite playlist, in green, and start it on a tap." Under 1 minute.
- "Take the now-playing tile, remove the progress bar and add the next song." Under 2 minutes.
- "Build a tile that shows how many minutes you listened today, with a ring." Under 3 minutes.
- "Make a tile with the line being sung." Under 1 minute, from the template.

## Build

- The same page style as DSN-01, with made-up data. Tile settings with the tabs Content, Look and Actions; the builder with block tree, live preview, data picker and action picker, working for the blocks these four tasks need.
- Write down where people hesitated, and change it before showing it to the next person.

## Verify

```sh
python -m http.server 8080 --directory plan/design/mockup/builder
```

## Done when

- The owner approved it. What was learned is in `mockup/builder/NOTES.md`, and proposals for `lobby.md` or `07-widgets.md` are in the summary.
