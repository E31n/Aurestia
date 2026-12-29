# Symphonia AAC decoder

The source files under `src/`, the package manifest, README and LICENSE come from
[symphonia-codec-aac 0.6.1](https://crates.io/crates/symphonia-codec-aac/0.6.1),
[upstream commit ee35874b571a35a9a6e15d3bc9a3aaf8f11fbeee](https://github.com/pdeljanov/Symphonia/tree/ee35874b571a35a9a6e15d3bc9a3aaf8f11fbeee/symphonia-codec-aac).
Copyright (c) 2019-2026 The Project Symphonia Developers. Original NihAV
contributions by Kostya Shishkov are credited in the source headers.
The files and local modifications are distributed under the [MPL-2.0](LICENSE).

Aurestia omits the upstream integration test target and package metadata.
`src/aac/mod.rs` validates the implicit AAC-LC element sequence and routes
3.0, 4.0 (rear center), 5.0 and 5.1 to canonical speaker planes.
`src/adts.rs` rejects unsupported multichannel profiles and channel changes.
Program configurations and 7.1 remain unsupported.

The earlier multichannel work in sympHH's MPL-2.0 decoder fork
(`vendor/symphonia-codec-aac/src/aac/mod.rs` at
`f56808cbf49255deb2e1064940ed397540a740bd`) was a reference for the routing.
Revisit the crates.io patch when upgrading Symphonia.
