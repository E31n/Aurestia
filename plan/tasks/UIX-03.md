+++
id = "UIX-03"
title = "App shell and player bar"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["UIX-01"]
resources = [
  "ui/au-ui-shell/src/window/",
  "ui/au-ui-shell/src/nav/",
  "ui/au-ui-shell/src/player_bar/",
  "ui/au-ui-shell/i18n/en/shell.ftl",
  "ui/au-ui-shell/tests/shell.rs",
  "ui/au-ui-shell/tests/shots/shell/",
  "ui/au-ui-shell/examples/shell.rs",
]
requirements = ["R-PLY-04", "R-Q-02"]
+++

# UIX-03 · App shell and player bar

**Goal:** The frame around every page: navigation, title bar, player bar, toasts.

**Read:** [10-ui](../contracts/10-ui.md), [app](../design/app.md), [language](../design/language.md)

## Interfaces

`Shell::new(cx: UiCx, reg: Registry)`. Pages come only from the registry; the shell knows no feature crate.

## Tests first

- `opens_registered_view_and_falls_back`: an unregistered route shows a friendly page, not a crash.
- `player_bar_reflects_slice`: title, time, like, volume, buffered range; each control sends the right intent.
- `time_moves_between_updates`: by `EngineApi::mono_ms` and one slice update, the shown time advances by itself while playing and stops when paused.
- `narrow_window_switches_layout` at 1100 px and 720 px.
- `back_and_forward` with mouse buttons and `Alt+Left`.
- `notices_become_toasts`, at most 3 at once, errors stay until dismissed.
- `requests_are_carried_out`, one after the other through `next_request`: `Open` goes to the page, `Command` runs it, `Browse` opens the browser (after asking when `ask` is set), `Raise` brings the window to the front.
- `widget_commands_need_their_permission`: with grants for `do:app` alone, "Like this song" does nothing and says so; with `do:library` it works.

## Build

- Custom title bar on Windows and Linux with working snap layouts and double-click; native on macOS.
- Remember window size and place under `ui.window`; if that monitor is gone, centre on the main one.
- Space toggles playback unless a text field has focus.
- Lobby and player pages hide the bar.

## Verify

```sh
cargo test -p au-ui-shell --locked --test shell
```

## Done when

- `cargo run -p au-ui-shell --example shell` works with `FakeEngine`.
