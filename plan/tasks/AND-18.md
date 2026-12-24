+++
id = "AND-18"
title = "Widget builder on Android"
milestone = "M4"
size = "M"
role = "secondary"
review = "standard"
gate = "none"
depends = ["AND-09", "AND-10", "HOM-17"]
resources = ["android/widget-builder/"]
requirements = ["R-HOM-10"]
+++

# AND-18 · Widget builder on Android

**Goal:** Build a widget on the sofa.

**Read:** [lobby](../design/lobby.md), [07-widgets](../contracts/07-widgets.md), [language](../design/language.md)

## Tests first

- `tasks_two_and_three_of_DSN_02` by touch.
- `every_built_in_widget_round_trips`.
- `preview_stays_visible` while a block's fields are open.
- `code_tab_is_read_only` on phones.

## Build

- One column: preview on top, blocks below, fields in a bottom sheet. Two panes on tablets.
- The same data and action lists as on the desktop, from `Query::WidgetCatalog`.

## Verify

```sh
cd android && ./gradlew :widget-builder:testDebugUnitTest
```

## Done when

- Works with `FakeCore`.
