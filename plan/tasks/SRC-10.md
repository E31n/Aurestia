+++
id = "SRC-10"
title = "Plugin author kit"
milestone = "M2"
size = "S"
role = "developer"
review = "standard"
gate = "none"
depends = ["SRC-09"]
resources = ["sdk/source-plugin/"]
requirements = ["R-SRC-02"]
+++

# SRC-10 · Plugin author kit

**Goal:** A plugin author can start in ten minutes and prove their plugin is correct.

**Read:** [09-source-plugin](../contracts/09-source-plugin.md)

## Interfaces

- `sdk/source-plugin/README.md`: guide with every call.
- `sdk/source-plugin/example/`: a small server that offers a folder of public-domain or generated audio.
- `sdk/source-plugin/check/`: `aurestia-plugin-check <url> [--token …]`, a standalone program that tests a running plugin and prints what fails.

## Tests first

- `example_passes_check`.
- `broken_examples_fail`: 6 variants with one mistake each are reported by name.

## Build

- The example uses only the Python standard library, so authors can read it in one sitting.
- Nothing about YouTube anywhere in this folder.

## Verify

```sh
cargo test --manifest-path sdk/source-plugin/check/Cargo.toml
```

## Done when

- The guide was followed from a clean folder and works.
