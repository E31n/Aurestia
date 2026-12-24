+++
id = "WGT-02"
title = "Script sandbox and widget trees"
milestone = "M3"
size = "L"
role = "primary"
review = "deep"
gate = "none"
depends = ["FND-04", "SPK-03"]
resources = [
  "crates/au-widgets/src/runtime/",
  "crates/au-widgets/src/tree/",
  "crates/au-widgets/tests/runtime.rs",
  "crates/au-widgets/tests/limits.rs",
  "crates/au-widgets/tests/golden/",
]
requirements = ["R-HOM-06"]
+++

# WGT-02 · Script sandbox and widget trees

**Goal:** Run a stranger's script safely and get a picture description back.

**Read:** [07-widgets](../contracts/07-widgets.md), [decisions](../decisions.md), [architecture](../architecture.md)

## Interfaces

```rust
pub struct Sandbox; impl Sandbox { pub fn load(main_js: &str, limits: Limits) -> Result<Self, WidgetError>; pub fn render(&mut self, ctx: &RenderCtx) -> Result<WidgetFrame, WidgetError>; pub fn press(&mut self, id: &str, ctx: &RenderCtx) -> Result<Vec<HostCall>, WidgetError>; }
pub fn check_tree(root: &Node) -> Result<(), TreeProblem>;
```

## Tests first

- `every_row_of_the_limits_table` has a test with a script that breaks it; the host goes on and the reason is right.
- `escape_attempts`: at least 40 known tricks (constructor chains, prototype pollution, `eval`, `Function`, getters that throw, proxies, symbols, huge strings, deep JSON). None reaches the host or another widget.
- `same_input_same_tree`: 200 renders are identical; `Date` and `Math.random` give fixed values.
- `helpers_build_nodes`: `column`, `row`, `text`, `cover`, … match golden JSON.
- `errors_show_line_and_column` for authors.

## Build

- Engine and enforcement as decided in `plan/spikes/SPK-03.md`. One instance per widget on a worker thread.
- Values cross the border as JSON-like data only. No host object is ever visible to a script.
- `ctx` is frozen.

## Verify

```sh
cargo test -p au-widgets --locked --test runtime --test limits
cargo check -p au-widgets --locked --target wasm32-unknown-unknown
```

## Done when

- A 10-minute fuzz run finds no crash, hang or growth of memory.
