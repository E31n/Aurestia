+++
id = "UIX-01"
title = "UI kit: theme, controls, motion, strings, routes"
milestone = "M1"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["ui/"]
requirements = ["R-Q-06", "R-Q-02", "R-UI-01"]
+++

# UIX-01 · UI kit: theme, controls, motion, strings, routes

**Goal:** Everything screens share, so ten people can build screens that look like one app.

**Read:** [10-ui](../contracts/10-ui.md), [language](../design/language.md), [app](../design/app.md)

## Interfaces

`UiCx`, `Nav`, `Registry` with `SettingsPage` and `Command`, `Tokens::get(cx)`, `picture(path)`, `t!`, `motion::{spring, Preset}`, `Playhead` (the playing time between two slices, and the chosen time after a seek), and controls: `icon_button`, `button`, `slider` (with buffered range), `segmented`, `switch`, `chip`, `field`, `card`, `empty_state`, `skeleton`, `toast`, `sheet`, `menu`.

## Tests first

- `theme_change_repaints_without_state_loss`.
- `theme_crossfade`: a new album blends tokens over 240 ms; reduced motion switches at once.
- `slider_keyboard_and_drag`: arrows move 1 %, `Home`/`End` jump, dragging reports live and final values separately.
- `every_control_has_role_and_label`: walks the accessibility tree of the gallery.
- `missing_string_shows_key_and_logs_once`.
- `every_module_registers`: each `ui/` crate's `register` calls one stub per module.
- `registry_can_be_asked`: `Registry::get(cx)` lists commands and settings pages in a fixed order; a second command with the same id is refused and logged.
- `chosen_time_stays`: after letting go, the time never jumps back, also with two quick seeks and an old slice in between. It gives way when the next song starts.
- `spring_settles`: each preset settles within its documented time and never overshoots by more than 8 %.
- Pictures of the gallery in light, dark and black, through `au_ui_kit::testing::shot`: the same view twice gives the same bytes.
- `command_without_a_word_is_not_for_widgets`: `widgets: None` is refused when the request comes with grants.

## Build

- `gpui-kit` sources and examples are the reference for how to write GPUI views. Note what you learned about version 0.3 in `ui/README.md` for the other UI tasks.
- Wrap `gpui-kit` controls; do not rebuild them. Map `ThemeTokens` onto its theme once.
- `nav`: history stack of 50, restores scroll position when going back.
- `cargo run -p au-ui-kit --example gallery` shows every control in every state.
- `testing::shot` as described under "Tests" in the [contract](../contracts/10-ui.md#tests), behind a feature. A failed comparison saves the new picture and the difference next to the old one.
- Icons: Lucide from `gpui-kit`.
- `build.rs` collects the `.ftl` files by folder, as in the contract.
- Write `lib.rs` and an empty `register` stub per module in **all** `ui/` crates, so later tasks stay in their own folders.

## Verify

```sh
cargo test -p au-ui-kit --locked --test kit
```

## Done when

- The gallery runs, and a feature crate can be written with only this crate and the contracts.
