+++
id = "SRC-11"
title = "Cover cache"
milestone = "M1"
size = "M"
role = "developer"
review = "standard"
gate = "none"
depends = ["FND-04"]
resources = ["crates/au-net/src/images/", "crates/au-net/tests/images.rs"]
requirements = ["R-LIB-01", "R-UI-01"]
+++

# SRC-11 · Cover cache

**Goal:** Any cover, at the right size, instantly the second time.

**Read:** [01-core](../contracts/01-core.md), [04-engine](../contracts/04-engine.md), [architecture](../architecture.md)

## Interfaces

```rust
pub struct Covers; impl Covers { pub fn new(files: Arc<dyn Files>, dir: String, fetch: Arc<dyn CoverFetch>, rt: Arc<dyn Runtime>) -> Self; pub async fn get(&self, id: CoverId, px: u32) -> Result<CoverData, CoreError>; pub async fn original(&self, id: CoverId) -> Result<Vec<u8>, CoreError>; pub fn trim(&self, max_bytes: u64); }
pub trait CoverFetch { fn fetch(&self, id: CoverId) -> BoxFut<'_, Result<Vec<u8>, CoreError>>; }     // asks the right provider
pub fn decode(bytes: &[u8], max_side: u32) -> Result<Rgba, CoreError>;                                  // safe decoder, shared with SRC-13
```

## Tests first

- `sizes_are_bucketed`: 200 px asks for the 256 bucket; buckets are 64, 128, 256, 512, 1024.
- `ten_requests_one_fetch`: parallel requests for the same cover call the provider once.
- `same_picture_stored_once`: equal bytes from two sources share one file.
- `bombs_are_refused`: a 30 000 × 30 000 PNG and an endless GIF return `InvalidInput` without using more than 64 MB.
- `missing_cover_is_remembered` for an hour.

## Build

- `image` crate with explicit size limits before decoding. Save as WebP or JPEG, quality 85.
- Files are named by content hash. Trim by last access, 512 MB default.

## Verify

```sh
cargo test -p au-net --locked --test images
```

## Done when

- A cached 256 px cover returns in under 2 ms.
