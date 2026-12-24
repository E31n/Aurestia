+++
id = "SPK-03"
title = "Spike: script engine for widgets"
milestone = "M0"
size = "S"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-01"]
resources = ["spikes/SPK-03/", "plan/spikes/SPK-03.md"]
requirements = ["R-HOM-06"]
+++

# SPK-03 · Spike: script engine for widgets

**Goal:** Pick the JavaScript engine by measuring safety first, then speed.

**Read:** [07-widgets](../contracts/07-widgets.md), [decisions](../decisions.md), [spike reports](../spikes/README.md)

## Tests first

Each engine runs the same scripts on Windows, and in the browser if it builds for `wasm32-unknown-unknown`:
- `while(true){}` and unbounded recursion stop within 50 ms and leave the host working.
- A memory bomb (`a=[]; for(;;) a.push(new Array(1e6))`) stops below 64 MiB of extra process memory.
- A script that makes the engine end the whole program (for Boa: an `AggregateError` whose `errors.length` is huge, boa#5657) must not take the app along. In the browser there is no second process to hide behind.
- `eval`, `Function`, `import()`, `globalThis.constructor.constructor("…")()` cannot reach anything.
- The "Next up" sample from the contract renders in under 2 ms after warm-up.

## Build

- Boa 0.22 with `RuntimeLimits` (loops, recursion, stack; it has no heap limit). QuickJS through `rquickjs` 0.15 with its memory limit and interrupt handler.
- For Boa's missing heap limit try, in this order: capping array and string growth through host hooks, a counting global allocator per call, a separate process on desktop.
- Record binary size added on each target.

## Verify

```sh
cargo run --release --manifest-path spikes/SPK-03/Cargo.toml
```

## Done when

- One engine is chosen for all targets, or a clear reason for two behind one interface.
- The report says for every row of the limits table in `07-widgets.md` how exactly it is enforced. WGT-02 builds from that.
