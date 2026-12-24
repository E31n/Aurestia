+++
id = "PLT-03"
title = "Network type and battery"
milestone = "M2"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["PLT-02"]
resources = ["crates/au-platform/src/network/", "crates/au-platform/tests/network.rs", "crates/au-platform/src/battery/"]
requirements = ["R-NET-01"]
+++

# PLT-03 · Network type and battery

**Goal:** Know whether we are online, whether data costs money, and whether we run on battery.

**Read:** [01-core](../contracts/01-core.md), [architecture](../architecture.md)

## Interfaces

`network::watch() -> watch::Receiver<Network>` and `battery::watch() -> watch::Receiver<Option<Battery>>` for Windows, Linux and macOS. They replace the stubs `DesktopPlatform` already calls.

## Tests first

- `maps_system_states` with a fake system layer.
- `flapping_is_smoothed`: changes shorter than 3 s are ignored.
- `unknown_is_unmetered`.
- `no_battery_is_none`, and changes of 1 % are not sent more than once a minute.

## Build

- Windows: `NetworkInformation` cost. Linux: NetworkManager. Battery: `starship-battery`.
- Online means "has a route", not "our server answers". Providers report the latter.

## Verify

```sh
cargo test -p au-platform --locked --test network
```

## Done when

- Manual check on Windows with "Set as metered connection".
