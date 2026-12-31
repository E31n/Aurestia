# Thank You & Credits

Aurestia is built on the shoulders of a huge amount of open-source software, thoughtful design work, open protocols, and public creative resources. This file collects our thanks to the people, projects, and references behind **both the app and the documentation website**.

For formal license texts and redistribution notices, see [LICENSE](LICENSE), [NOTICE.md](NOTICE.md), the `SOURCES.md` files inside [`assets/`](assets/), and [`site/src/content/docs/license.mdx`](site/src/content/docs/license.mdx).

---

## Project references & design inspiration

- **[sympHH (`symphh-rs/symphh-player`)](https://github.com/symphh-rs/symphh-player)** (GPL-3.0) — Reference music player for language, design, and feature ideas across lyrics lookup, Japanese readings and selectable dictionaries, artist pictures, and cover caching. The Android and GPUI visualizers adapt its drawing, colour and blurred artwork techniques. See the [visualizer credits](ui/au-ui-kit/src/visualizer/NOTICE.md) and [Android credits](android/live/NOTICE.md).
- **Arknights** (**Hypergryph** / **Yostar**) — Inspiration for the home screen composition, character placement, themed lobby presets and status tiles.
- **[Lens (`@lens_the_martyr`)](https://www.youtube.com/@lens_the_martyr)** — YouTube channel whose custom Arknights UI themes, lobby concepts, and graphic design breakdowns inspired Aurestia's lobby skins and visual craft.
- **[Kando](https://github.com/kando-menu/kando-menu.github.io)** by **Simon Schneegans** — Our landing site and wiki draw heavily from Kando's calm editorial layout. The bokeh backdrops, painted splash overlays, and luminance image mask (recolored to `#9FA0FF`) are adapted under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), and the falling petal and scroll-reveal components under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
- **[*Arknights: Endfield — Endfield Echoes: Cosmic Whispers*](https://www.youtube.com/watch?v=MTfkyeYFpWs)** — Conceptual inspiration for the celestial etched-record astrolabe illustration on the landing page hero.
- **[Astro](https://astro.build/)** & **[Starlight](https://starlight.astro.build/)** — Static site generator, docs layout, Pagefind search integration, and sitemap tooling powering [`site/`](site/).
- **[astro-icon](https://github.com/natemoo-re/astro-icon)** & **`@iconify-json/solar`** — Icon rendering across the site.

## Artwork, icons & typography

- **[Solar Icon Set](https://www.figma.com/community/file/1166831539721848736)** by **480 Design** (`@iconify-json/solar`, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)) — Used across the desktop app, Android app, and documentation site. See [`ui/au-ui-kit/icons/LICENSE.md`](ui/au-ui-kit/icons/LICENSE.md).
- **[Inter](https://github.com/rsms/inter)** by **Rasmus Andersson and The Inter Project Authors** (SIL OFL 1.1) — Default interface typeface.
- **[Google Fonts](https://fonts.google.com/)** (SIL OFL 1.1) — Display fonts shipped for the built-in lobby skins: *Instrument Serif*, *IM Fell English SC*, *Federo*, *Russo One*, *Oswald*, *Bevan*, *Playfair Display*, *Old Standard TT*, *Courier Prime*, *Cinzel*, *Sacramento*, *Jost*, *Gloock*, and *Outfit*. Full provenance and subset notes are in [`assets/skins/SOURCES.md`](assets/skins/SOURCES.md).
- **[Arkpedia](https://github.com/arkpedia/arkpedia-skin-assets/tree/2de60c2701a4f3b6a32850028e6f91222add5505)** — The character picker bundles [an index of 1,399 outfit filenames](assets/operators.txt). It loads the corresponding portraits from remote links. The optional animation packs shown in the gallery are separate. Arknights characters, illustrations and animations belong to **Hypergryph**, **Yostar** and their respective rights holders.
- **Aurestia logo** — The project owner drew [`aurestia.svg`](assets/brand/aurestia.svg). See the [brand notes](assets/brand/SOURCES.md).
- **Website glyphs** — Starlight supplies the GitHub and YouTube icons in the header. The footer uses inline Reddit, X, Facebook and LinkedIn glyphs. The download cards use an inline Windows mark and Solar’s server, laptop, phone, globe and code icons. Each brand retains its own marks. The Solar attribution applies only to the Solar icons.

## Promotional media

The [screenshot gallery](docs/SCREENSHOTS.md) credits the preview recordings and identifies the separate Discord example. The CC0 listings for those eight recordings do not establish permission to reuse the covers, lyrics, translations, character artwork, interfaces or marks visible in the captures. Their appearance in this noncommercial project implies no endorsement.

Rights holders can [request a credit correction, replacement or removal](docs/SCREENSHOTS.md#media-corrections-and-removal) through the [documentation issue form](https://github.com/E31n/Aurestia/issues/new?template=docs_report.yml).

## Core frameworks, audio & runtimes

### Rust & desktop / web

- **[GPUI](https://www.gpui.rs/)** / `gpui-kit` & `gpui_renderer_wgpu` — Hardware-accelerated UI on desktop and web.
- **Audio & DSP:** `symphonia`, `opus-pure`, `cpal`, `rubato`, `timestretch`, `realfft`, `biquad`, `ebur128`, `bliss-audio`.
- **Metadata, text & search:** `lofty`, `encoding_rs`, `chardetng`, `nucleo-matcher`, `lindera` (Japanese tokenization), `pinyin`, `fluent-bundle`, `unic-langid`, `quick-xml`.
- **Storage & imaging:** `rusqlite`, `sqlite-wasm-rs`, `sqlite-wasm-vfs`, `image`, `material-colors`, `zip`, `notify`.
- **Networking, relay & crypto:** `tokio`, `axum`, `tower-http`, `reqwest`, `rustls`, `rustls-platform-verifier`, `tokio-tungstenite`, `chacha20poly1305`, `mdns-sd`, `rupnp`, `rust_cast`.
- **Desktop integration & scripting:** `souvlaki`, `tray-icon`, `global-hotkey`, `keyring`, `discord-rich-presence`, `starship-battery`, `zbus`, `windows`, **[QuickJS](https://bellard.org/quickjs/) / [rquickjs](https://github.com/DelSkayn/rquickjs)** (MIT — sandboxed widget and plugin runtime, see [`packaging/QuickJS-LICENSE.txt`](packaging/QuickJS-LICENSE.txt) and [`packaging/rquickjs-LICENSE.txt`](packaging/rquickjs-LICENSE.txt)), and **[Wasmtime](https://wasmtime.dev/)**.
- **Cross-platform & web tooling:** **[UniFFI](https://mozilla.github.io/uniffi-rs/)**, `jni`, `wasm-bindgen`, **[Trunk](https://trunkrs.dev/)**, `wasm-pack`.

### Android

- **Jetpack Compose**, **Media3**, **Navigation3**, **WorkManager**, **Glance**, **AndroidX Core / Activity / Lifecycle**, **Kotlin Coroutines**, **Coil**, **Haze**, **JNA**, **CameraX**, **ZXing**, and `cargo-ndk`.

Full crate and library versions are listed in [`plan/dependencies.md`](plan/dependencies.md), `Cargo.lock`, and `android/gradle/libs.versions.toml`.

## Open protocols, servers & optional services

Aurestia works with or optionally integrates with:

- **[Navidrome](https://www.navidrome.org/)**, **[OpenSubsonic](https://opensubsonic.netlify.app/)**, and **[Jellyfin](https://jellyfin.org/)** — Self-hosted music server ecosystems.
- **[LRCLIB](https://lrclib.net/)** — Optional synchronized lyrics lookup.
- **[Cover Art Archive](https://coverartarchive.org/)**, **iTunes**, and **Deezer** — Optional missing cover art lookups.
- **[ListenBrainz](https://listenbrainz.org/)** and **[Last.fm](https://www.last.fm/)** — Optional scrobbling.
- **[MyMemory](https://mymemory.translated.net/)** and **[LibreTranslate](https://libretranslate.com/)** — Optional lyric translation.
- **[Discord](https://discord.com/)** — Optional Rich Presence on desktop.
- **[AutoEq](https://github.com/jaakkopasanen/AutoEq)** — Reference for user-imported parametric EQ text files (no precomputed AutoEq database is bundled; see [`assets/eq/SOURCES.md`](assets/eq/SOURCES.md)).
- **IPADIC** — Optional Japanese dictionary data for readings and search.

## Packaging, tooling & community

- **[WiX Toolset](https://github.com/wixtoolset/wix)** builds the per-user Windows MSI. The earlier EXE installers used [Inno Setup](https://jrsoftware.org/isinfo.php).
- **[GitHub Actions](https://github.com/features/actions)** — Reproducible manual release builds.
- **Everyone who tests, files issues, reports bugs, shares feedback, or supports Aurestia on [Ko-fi](https://ko-fi.com/thunderblaze)** — thank you.
