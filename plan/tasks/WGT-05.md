+++
id = "WGT-05"
title = "App data and actions for widgets"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-widgets/src/catalog/", "crates/au-widgets/tests/catalog.rs"]
requirements = ["R-HOM-08"]
+++

# WGT-05 · App data and actions for widgets

**Goal:** One list of everything the app can show and do, used by tiles, widgets and the builder.

**Read:** [07-widgets](../contracts/07-widgets.md), [04-engine](../contracts/04-engine.md), [06-home](../contracts/06-home.md)

## Interfaces

```rust
pub trait AppData: MaybeSend + MaybeSync { fn slices(&self) -> &Slices; fn query(&self, q: Query) -> BoxFut<'static, Result<QueryResult, CoreError>>; fn art(&self, art: &ArtRef) -> ArtState /* starts loading when needed */; }
pub fn topic(name: &str, app: &dyn AppData) -> Option<serde_json::Value>;                              // the table "App data"
pub fn list(spec: &DataSpec, app: &dyn AppData) -> BoxFut<'static, Result<Vec<serde_json::Value>, CoreError>>;     // the lists from the library
pub fn resolve(action: &Action, app: &dyn AppData) -> Result<Resolved, ActionError>;                   // Resolved { Intent(Intent), Screen(UiRequest) }
pub fn catalog(app: &dyn AppData) -> WidgetCatalog;     pub fn needs(action: &Action) -> Permission;
```

## Tests first

- `every_value_of_the_table_exists` and has the type the contract implies, with a full and with an empty library.
- `every_action_becomes_the_right_intent`: one row per action, with good, missing and wrong arguments.
- `queue_entries_have_their_own_id`: a song that is in the queue twice can be jumped to twice.
- `every_list_field_works`; `daily_pick_stays_the_same_for_a_day`.
- `nothing_private`: no address, user name, path or token in any value.
- `every_playback_queue_and_sound_intent_is_reachable` through some action, or is listed as left out with a reason.
- `catalog_has_labels_and_samples` for every entry.

## Build

- Values are plain JSON. A change of one slice rebuilds only its topic.
- `home.hideTiles` becomes the command of the same name; every other `app.*` action becomes its `UiRequest`.
- When a later task adds something people would want on their home screen, it adds an entry here through a small `CCR-` task.

## Verify

```sh
cargo test -p au-widgets --locked --test catalog
```

## Done when

- The tables in `07-widgets.md` and the catalogue are compared by a test.
