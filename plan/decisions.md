# Decisions

Append-only. To change one, add a new entry that names the old one. "Owner" means the maintainer decided it.

| # | Decision | Why | Rejected |
|---|---|---|---|
| ADR-01 | One Rust core owns all logic. UIs render slices and dispatch intents (owner) | Protocols, merging, queue and lyrics are written once | Logic per platform |
| ADR-02 | **GPUI for desktop and web**, one codebase, WASM build for the browser (owner, 2026-12-24) | GPUI 0.3 runs on Windows, Linux, macOS and in browsers. No web-specific UI code | Tauri + Svelte; a separate Svelte web app |
| ADR-03 | Jetpack Compose for Android, through UniFFI (owner) | GPUI's Android backend is still three open pull requests (#330, #581, #861) | GPUI on Android. Look again once a backend ships in a release |
| ADR-04 | Licence is **GPL-3.0-only** (owner, 2026-12-24) | Lets us port sympHH code and link `bliss-audio`, both GPL-3.0-only | MIT/Apache-2.0 |
| ADR-05 | Desktop and web are finished first; Android runs beside them and lands one milestone later (owner) | One UI codebase gives two platforms | Android first; all three together |
| ADR-06 | The lobby is data (`HomeDoc`) solved in the core | Two renderers must look the same; presets and packs need a format anyway | Hard-coded screens per platform |
| ADR-07 | *Replaced by ADR-21.* Tilted panels use stock GPUI primitives: projected paths and image strips | No fork to maintain, and it works on all four GPUI renderers including WebGL | Patching GPUI with a projected-texture primitive |
| ADR-08 | Script widgets run in the core and return a tree; platforms draw it natively (owner wants widgets in the first release) | One sandbox to secure, one widget for all platforms | `gpui-shell` (GPUI only, at feasibility stage); WebViews; per-platform scripting |
| ADR-09 | Art is a link the user can change, cached after the first load, with a built-in fallback (owner) | People use official or fan art without us shipping it | Bundling character art |
| ADR-10 | External sources speak a small HTTP protocol; YouTube Music is a separate project using it (owner) | Works in the browser too, keeps fragile code and its risks out of this repository, no downloaded code for app stores to reject | WASM modules in-process (not possible in a browser host); built-in support |
| ADR-11 | Desktop and web share one audio engine: Symphonia + `au-dsp` + cpal | Gapless, EQ, crossfade and visualisers behave the same; we need raw samples | libmpv (no samples, no browser); HTML5 `<audio>` |
| ADR-12 | Android starts with Media3 ExoPlayer behind the same trait (owner). SPK-05 also measures running `au-audio` behind Media3's `SimpleBasePlayer` | If battery and stability match, crossfade, EQ, ambient and automix come for free on Android | Deciding without numbers |
| ADR-13 | SQLite everywhere, in the browser on OPFS inside a worker | One schema, one search engine | IndexedDB with a second implementation |
| ADR-14 | Many small crates | A crate or module folder is the unit one agent locks with tri. sympHH's single 323 KB `app.rs` could never be worked on in parallel | One big crate |
| ADR-15 | A recording is one track; album membership is separate | Merging an original and a deluxe edition must not punch holes in either album page | One row per file; one album per track |
| ADR-16 | The controller merges routine tasks. The owner approves tasks marked `gate = "owner"` (owner, 2026-12-24) | Work does not queue behind one person | Owner approves every merge |
| ADR-17 | The GitHub repository is private in `E31n` | GitHub shows followers "creates a public repository"; the owner wants no follower notified. tri also stores lock tokens in plain text on `tri/state` | Public from day one. Changing it to public later is a visible event too, so do it from an account without those followers |
| ADR-18 | A small self-hosted relay serves the web app, proxies art and CORS-blocked servers, and later carries rooms and handoff | The threaded web build needs COOP/COEP headers that static hosts like GitHub Pages cannot send | Browser-only hosting |
| ADR-19 | Mixes, statistics and bookmarks move into M3 (planner, 2026-12-24) | Every lobby tile of the first public release must open a finished page | "Coming soon" tiles |
| ADR-20 | Casting is an `AudioBackend` that wraps the local one (`CastSwitch`, CON-05) (planner, 2026-12-24) | The engine and the UI see cast devices as ordinary outputs | A second playback path in the engine |
| ADR-21 | **Lobby tiles are flat** and drawn with ordinary interface elements. Replaces ADR-07 (owner, 2026-12-24) | The tilt was only an example of how much people can change. Flat tiles need no 3D maths, look right on every platform, and can hold any control the app has | Tilted planes |
| ADR-22 | One widget format for built-in and user-made widgets: blocks filled with app data, or a script. Both run in the core. Extends ADR-08 (owner wants widgets that use every app feature; format by the planner, 2026-12-24) | What we ship is what users can open, change and share. One set of built-in widgets serves GPUI and Compose | Built-in tiles in Rust and again in Kotlin; scripts as the only way to make a widget |
| ADR-23 | The controller may push `critical` to `origin` after every merge (owner, 2026-12-24) | Other machines can take tasks | Asking each time |
| ADR-24 | No automatic CI. Every workflow has only `workflow_dispatch`; the same checks run on the owner's PC with `tools/check.py` (owner, 2026-12-24) | GitHub Actions minutes are limited | Runs on every push, pull request or schedule |
| ADR-25 | **Four agents with an equal say** develop and review everything. A card enters `develop` with four approvals and passing checks; the owner approves every batch into `critical`. Replaces ADR-16 and moves the pushes of ADR-23 to `develop` (owner, 2026-12-24) | Quality comes before speed, and work never waits for one person | One agent deciding; votes instead of evidence; the owner approving every single merge |
| ADR-26 | No lyrics on the lobby by default. Whoever wants them there builds a widget with the `lyric` block (owner, 2026-12-24) | They have their own page; the lobby stays calm | A speech bubble with the current line in every preset |
