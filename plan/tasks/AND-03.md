+++
id = "AND-03"
title = "Compose design system"
milestone = "M4"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["AND-01"]
resources = ["android/design/"]
requirements = ["R-UI-01", "R-Q-02", "R-Q-06"]
+++

# AND-03 · Compose design system

**Goal:** Android looks like Aurestia and feels like Android.

**Read:** [10-ui](../contracts/10-ui.md), [language](../design/language.md), [app](../design/app.md)

## Interfaces

`AurestiaTheme(theme: ThemeSlice)`, `Tokens`, `Cover`, `TrackRow`, `TrackList`, `TrackMenu`, `Seekbar`, `Chip`, `EmptyState`, `Notices`, motion presets, `Route` navigation helpers.

## Tests first

- `every_token_is_mapped`: each field of `ThemeTokens` reaches a Compose colour.
- `track_list_50k` pages and keeps its place.
- `touch_targets_are_48dp` and every element has a description.
- `strings_match_fluent`: keys in `strings.xml` equal those in the `.ftl` files of the shared screens.
- Screenshot tests in light, dark, black, and 200 % font size.

## Build

- Material 3 components with our tokens. Frosted surfaces with Haze; plain ones below Android 12.
- Predictive back everywhere.
- Large screens: two panes from 840 dp.

## Verify

```sh
cd android && ./gradlew :design:testDebugUnitTest
```

## Done when

- A gallery activity shows every component.
