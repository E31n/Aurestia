+++
id = "SRC-13"
title = "Art links"
milestone = "M3"
size = "M"
role = "developer"
review = "deep"
gate = "none"
depends = ["SRC-11", "LIB-06", "SRC-01"]
resources = ["crates/au-net/src/art/", "crates/au-net/tests/art.rs"]
requirements = ["R-HOM-03"]
+++

# SRC-13 · Art links

**Goal:** Paste a link to a picture or to the page it is on; it shows, and keeps showing offline.

**Read:** [06-home](../contracts/06-home.md), [05-store](../contracts/05-store.md)

## Interfaces

```rust
pub struct ArtLoader; impl ArtLoader { pub fn load(&self, art: &ArtRef, display_px: u32) -> watch::Receiver<ArtState>; pub async fn preview(&self, link: &str) -> Result<ArtPreview, ArtProblem>;
    pub async fn sound(&self, sound: &SoundRef) -> Result<String /* a path in Files */, ArtProblem>; pub fn pin(&self, urls: &[String]); }
```

## Tests first

With `FixtureServer` standing in for each site:
- `resolves_all_four_kinds`: direct image, wiki file page (also with `?title=File:` and URL-encoded names), Zerochan post, page with `og:image`.
- `offline_uses_cache`, `offline_without_cache_uses_fallback`, and it loads by itself once online.
- `bad_links_fall_back`: dead link, login page, SVG, 40 MB file, 12 000 px image, redirect loop. Each gives its own `ArtProblem`.
- `last_good_copy_survives_a_404`.
- `moving_pictures_stay_whole`: GIF, animated WebP and APNG are kept as they came and marked `moving`; 601 frames or 2 100 px are `TooLarge`.
- `sounds_are_fetched_alike`: a link and a file to WAV, Ogg, Opus and MP3; a picture, 11 s or 2.1 MiB are refused.
- `honest_user_agent`: `Aurestia/…`, with ` - name` for Zerochan when set; never a browser's.
- `polite`: 1 request per second per host, 60 per minute for Zerochan.
- `pinned_art_is_not_evicted`.
- `privacy_switch_blocks_it`.

## Build

- Use the resolver table and limits from `06-home.md`. Decode with `images::decode`.
- MediaWiki: find the API next to the page (`/api.php`), else through `<link rel="EditURI">`.
- On the web, hosts without CORS go through the relay when one is configured, else `Blocked`.
- Pictures are stored through `Files`, so the browser keeps them too.
- No list of artworks in code. Links live in presets and settings.

## Verify

```sh
cargo test -p au-net --locked --test art
```

## Done when

- A manual run with one real link of each kind works; results in the summary, no images committed.
