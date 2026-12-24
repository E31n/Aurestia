+++
id = "REL-05"
title = "Accessibility review"
milestone = "M3"
size = "S"
role = "secondary"
review = "standard"
gate = "none"
depends = ["APP-04"]
resources = ["plan/reports/accessibility.md", "ui/au-ui-a11y/"]
requirements = ["R-Q-02"]
+++

# REL-05 · Accessibility review

**Goal:** The app can be used without a mouse, without perfect sight, and without motion.

**Read:** [quality](../quality.md), [10-ui](../contracts/10-ui.md), [lobby](../design/lobby.md)

## Tests first

- `tree_audit`: opens every route with `FakeEngine`; each interactive element has a role, a name and a keyboard path.
- `contrast_audit` over all skins and theme modes.
- `reduced_motion_audit`: no frame requests 500 ms after a change.

## Build

- Manual pass with Narrator and Orca through: add a source, find a song, play, open the lobby, leave edit mode.
- Report problems with route, severity and owner task. Fixes are separate cards.

## Verify

```sh
cargo test -p au-ui-a11y --locked
```

## Done when

- The report exists, and every severe problem has a card.
