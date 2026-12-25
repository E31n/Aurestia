+++
id = "CON-08"
title = "Connect screens"
milestone = "M6"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-05", "UIX-27"]
resources = [
  "ui/au-ui-shell/src/connect/",
  "ui/au-ui-shell/i18n/en/connect.ftl",
  "ui/au-ui-shell/tests/connect.rs",
  "ui/au-ui-shell/tests/shots/connect/",
  "ui/au-ui-shell/src/player_bar/",
]
requirements = ["R-CON-01", "R-CON-02", "R-CON-03"]
+++

# CON-08 · Connect screens

**Goal:** "Play on…" is one button away, and a room is one link away.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [04-engine](../contracts/04-engine.md)

## Interfaces

View for `Connect`, also as a settings page; the device menu in the player bar; a room page with people, queue and link.

## Tests first

- `one_menu_for_all_outputs`: sound cards, cast devices, own devices.
- `pairing_by_qr_and_link`.
- `room_link_opens_the_web_app_in_the_room`.
- `who_added_what` in the room queue.
- `sharing_audio_is_explained` right next to its switch.
- `no_relay_explains_how_to_get_one`.

## Build

- Names people type are shown as plain text, at most 32 characters.

## Verify

```sh
cargo test -p au-ui-shell --locked --test connect --test shell
```

## Done when

- Works with `FakeEngine`.
