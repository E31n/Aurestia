+++
id = "ENG-04"
title = "Engine spine: router, stubs, builder"
milestone = "M1"
size = "L"
role = "developer"
review = "deep"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-engine/"]
requirements = ["R-Q-01"]
+++

# ENG-04 · Engine spine: router, stubs, builder

**Goal:** Intents in, slices out, and a place for every later feature that nobody has to edit twice.

**Read:** [04-engine](../contracts/04-engine.md), [architecture](../architecture.md), [01-core](../contracts/01-core.md)

## Interfaces

Everything in the section "Inside `au-engine`" of the contract: the router, one stub module per row, `EngineBuilder`, `ProviderFactories`, `Hooks`, `EngineCx`.

## Tests first

- `intents_run_in_order_per_domain`, and of 1 000 waiting volume changes only the last one is carried out.
- `slow_domain_does_not_block_others`: a 5 s library intent does not delay `Playback::Toggle`.
- `every_intent_and_query_has_an_owner`: each variant reaches the module named in the contract's table.
- `unfilled_stub_is_a_friendly_notice`: `Unsupported` becomes "not here yet", not an error.
- `every_listener_starts_once`.
- `unchanged_slice_is_not_published`.
- `failing_handler_becomes_a_notice`: the error code maps to a notice key; the engine keeps running.
- `panicking_handler_is_contained`: the module starts again from what the store holds and an error notice appears; the third time within a minute it stays off.
- `shutdown_flushes`: `shutdown().await` stops the listeners in reverse order and waits up to 2 s for them. Dropping the engine cancels without waiting, also on the only thread there is.
- `no_event_is_lost`: a listener that sleeps for a minute gets every `Event` afterwards, in order.
- `early_messages_wait`: a notice and a request sent before anybody listens reach the first listener.
- `system_slice_follows_platform`.
- `requests_reach_the_screen`: what a handler sends as `UiRequest` arrives at every listener.
- `frames_are_separate`: a new frame of one widget wakes only those who watch that one.

## Build

- One task per domain with its own queue. Playback and queue share one task, because they change together.
- Handlers are stubs with their final signatures. This task fills none of them. `compose/{desktop,web,android}.rs` exist as empty files, chosen by target.
- In the browser a panic ends the program; there, `panicking_handler_is_contained` is skipped with a reason.

## Verify

```sh
cargo test -p au-engine --locked --test bus
cargo check -p au-engine --locked --target wasm32-unknown-unknown
```

## Done when

- `EngineBuilder` with fakes builds in under 5 ms in tests.
- A later card can be done by changing only its own folder. Try it with one throwaway handler.
