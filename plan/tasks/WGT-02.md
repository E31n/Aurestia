+++
id = "WGT-02"
title = "Script sandbox"
milestone = "M3"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["WGT-06", "SPK-03"]
resources = [
  "crates/au-widgets/src/runtime/",
  "crates/au-widgets/tests/runtime.rs",
  "crates/au-widgets/tests/limits.rs",
  "crates/au-widget-guest/src/",
]
requirements = ["R-HOM-06"]
+++

# WGT-02 · Script sandbox

**Goal:** Run a stranger's script safely and get a widget back.

**Read:** [07-widgets](../contracts/07-widgets.md), [decisions](../decisions.md), [architecture](../architecture.md), [spike reports](../spikes/README.md)

## Interfaces

```rust
pub struct Sandbox; impl Sandbox { pub fn load(main_js: &str, limits: Limits) -> Result<Self, WidgetError>; pub fn render(&mut self, ctx: &RenderCtx) -> Result<serde_json::Value, WidgetError>; pub fn press(&mut self, id: &str, ctx: &RenderCtx) -> Result<Vec<Action>, WidgetError>; }
```
The returned tree goes through `frame::finish` of WGT-06, like that of a block widget.

## Tests first

- `every_script_row_of_the_limits_table` has a test with a script that breaks it; the host goes on and the reason is right.
- `escape_attempts`: at least 40 known tricks (constructor chains, prototype pollution, `eval`, `Function`, getters that throw, proxies, symbols, huge strings, deep JSON). None reaches the host or another widget.
- `same_input_same_tree`: 200 renders are identical; `Date` and `Math.random` give fixed values.
- `helpers_build_blocks`: one helper per block of the contract, and `ctx.do` for every action name.
- `errors_show_line_and_column` for authors.

## Build

- Engine and enforcement as decided in `plan/spikes/SPK-03.md` (ADR-37), section "For WGT-02". One instance per widget on a worker thread.
- `crates/au-widget-guest` is the module with QuickJS. `au-widgets/build.rs` compiles it for `wasm32-unknown-unknown` and precompiles it for the target. The app itself gets no compiler, only `wasmtime` with `runtime` and `std`. The coordinator adds the empty guest crate, the dependencies and this part of `build.rs` before the card starts, from `spikes/SPK-03`.
- Only bytes from our own build are ever given to `Module::deserialize`.
- Values cross the border as JSON-like data only. No host object is ever visible to a script. `ctx` is frozen.

## Verify

```sh
cargo test -p au-widgets --locked --test runtime --test limits
cargo check -p au-widgets --locked --target wasm32-unknown-unknown
```

## Done when

- A 10-minute fuzz run finds no crash, hang or growth of memory.
