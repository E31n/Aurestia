# Dependencies

FND-02 adds all of these at once, except where a spike still picks one of two, so later tasks never touch `Cargo.toml` or `Cargo.lock`. Versions and licences were read from crates.io and Google Maven on 2026-12-24. Pin exactly what is listed; upgrades are `DEP-` tasks.

## Rust

| Crate | Version | Licence | For |
|---|---|---|---|
| `gpui-kit` | =1.1.0 (brings GPUI 0.3.0, needs Rust 1.100) | Apache-2.0 | UI |
| `gpui_renderer_wgpu` | =0.3.0, feature `test-support` | Apache-2.0 | Tests only: pictures without a window |
| `raw-window-handle` | 0.6.2 | MIT/Apache-2.0/Zlib | The window's handle for media keys |
| `symphonia` | 0.6.1, features `aac aiff alac flac isomp4 mkv mp3 ogg pcm vorbis wav` | MPL-2.0 | Decoding |
| `opus-pure` | =0.2.7 | BSD-3-Clause | Opus |
| `cpal` | 0.18.2 | Apache-2.0 | Audio output |
| `rubato` | 5.1.1 | MIT/Apache-2.0 | Resampling |
| `timestretch` | =0.17.0 | MIT | Speed and pitch |
| `realfft` | 3.5.1 | MIT | Spectrum |
| `biquad` | 0.6.0 | MIT/Apache-2.0 | EQ filters |
| `ebur128` | 0.1.11 | MIT | Loudness |
| `bliss-audio` | 0.14.0, `default-features = false`, feature `analysis` (takes PCM, no FFmpeg) | GPL-3.0-only | Vibe features |
| `lofty` | 0.26.0 | MIT/Apache-2.0 | Tags |
| `encoding_rs` 0.8.44, `chardetng` 1.0.0 | | MIT/Apache-2.0, BSD-3-Clause | Old tags that are not UTF-8 |
| `rusqlite` | 0.44.0, feature `bundled` | MIT | Database |
| `sqlite-wasm-rs` 0.7.1, `sqlite-wasm-vfs` 0.3.1 (`sahpool`) | | MIT | Database in the browser |
| `nucleo-matcher` | 0.3.1 | MPL-2.0 | Fuzzy ranking |
| `reqwest` | 0.13.5, `rustls-no-provider` | MIT/Apache-2.0 | HTTP |
| `rustls` 0.23.49 with `ring`, `rustls-platform-verifier` 0.7.1 | | MIT/Apache-2.0/ISC | Certificates, also those the user trusts by hand |
| `tokio` | 1.55.0 | MIT | Runtime (native), `sync` everywhere |
| `futures-util` | 0.3.34, only `std` | MIT/Apache-2.0 | Streams |
| `serde` 1, `serde_json` 1, `thiserror` 2, `tracing` 0.1, `bitflags` 2 | latest | MIT/Apache-2.0 | Basics |
| `tracing-subscriber` | 0.3.24, `env-filter` | MIT | Log files of the programs |
| `serde_bytes` 0.11.19, `serde_path_to_error` 0.1.20 | | MIT/Apache-2.0 | Bytes in messages; naming what is wrong in a document |
| `rmp-serde` | 1.3.1 | MIT | Messages between page and worker |
| `quick-xml` | 0.43.0 | MIT | TTML, DLNA |
| `serde-saphyr` | 3.1.0 | MIT/Apache-2.0 | `lyricsfile` of lrclib (YAML) |
| `notify` | 9.0.1 | CC0-1.0 | Folder watching |
| `image` | 0.25 | MIT/Apache-2.0 | Pictures |
| `material-colors` | 0.5.0 | MIT/Apache-2.0 | Palettes |
| `lindera` | 7.4.3 | MIT | Japanese |
| `pinyin` | 0.11.0 | MIT | Chinese |
| `rquickjs` | =0.15.0, only inside the guest module (WGT-02 adds it) | MIT | Widget scripts: QuickJS-ng |
| `wasmtime` | =52.0.1, only `runtime` and `std` in the app; `cranelift` on the building PC (WGT-02 adds it) | Apache-2.0 WITH LLVM-exception | Runs the guest module on computers and phones |
| `souvlaki` | 0.9.3, `use_zbus` | MIT | Media keys |
| `keyring` | 4.2.0 | MIT/Apache-2.0 | Secrets |
| `zbus` | 5.19.0 | MIT | Linux: type of network |
| `discord-rich-presence` | 1.2.0 | MIT | Discord |
| `rupnp` 3.0.0, `rust_cast` 0.21.0 | | MIT | Casting |
| `fluent-bundle` 0.16.0, `unic-langid` 0.9.6 | | Apache-2.0/MIT | Strings |
| `uniffi` | 0.33.0 | MPL-2.0 | Android bindings |
| `jni` | 0.22.5, the one of `rustls-platform-verifier` | MIT/Apache-2.0 | Starting Android's certificate check |
| `wasm-bindgen` =0.2.130, `wasm-bindgen-futures` 0.4.80, `js-sys` and `web-sys` 0.3.107 | | MIT/Apache-2.0 | Browser |
| `windows` | 0.101.0 | MIT/Apache-2.0 | Network cost, device notices |
| `tray-icon` 0.29.0 with `ksni` (no GTK on Linux), `global-hotkey` 0.11.0 | | MIT/Apache-2.0 | Desktop extras |
| `starship-battery` | 0.12.0 | ISC | Battery level |
| `axum` 0.8.9, `tower-http` 0.7.1 | | MIT | Relay, small servers |
| `tokio-tungstenite` | 0.30.0, `rustls-tls-native-roots` | MIT | Rooms and handoff |
| `chacha20poly1305` 0.11.0, in the browser with `getrandom` 0.4.4 (`wasm_js`) | | MIT/Apache-2.0 | Encrypting them |
| `mdns-sd` | 0.23.1 | MIT/Apache-2.0 | Finding devices at home |
| `zip` | 9.10.1 | MIT | Theme packs, widgets |
| `url` 2.5.9, `base64` 0.23.1, `sha2` 0.11.3, `md-5` 0.11.0 (Subsonic and Last.fm need MD5) | | MIT/Apache-2.0 | Protocols |
| `unicode-normalization` | 0.1.26 | MIT/Apache-2.0, Unicode-3.0 | Match keys |
| `jiff` | 1.1.1 | MIT/Unlicense | Dates |
| `fastrand` | 2.5.0 | MIT/Apache-2.0 | Seeded randomness |
| `proptest` 1.12.0, `tempfile` 3.27.0, `wasm-bindgen-test` 0.3.80 | | MIT/Apache-2.0 | Tests only |

Tools, installed by FND-01 when missing: `trunk` 0.22.3, `wasm-pack` 0.15.2, `cargo-deny` 0.22.3, `cargo-sweep` 0.8.0.

`rust_cast` brings a second crypto library along (`aws-lc-rs`), but only with the feature `cast`. With two of them `rustls` cannot choose by itself, so every program installs `ring` as the default when it starts.

Checked and refused: `symphonia-adapter-fdk-aac` (Fraunhofer licence, not GPL-compatible), `@applemusic-like-lyrics/*` (AGPL-3.0), `rubberband` bindings (not needed).

## Android

| Library | Version |
|---|---|
| Android Gradle Plugin / Kotlin | 9.5.3 / 2.5.0 |
| Compose BOM | 2026.12.00 |
| Media3 | 1.11.2 |
| Navigation3 | 1.2.2 |
| WorkManager / Glance | 2.12.0 / 1.2.0 |
| Coil (`coil-compose`, `coil-gif`) / Haze / JNA | 3.7.0 / 2.3.0 / 5.19.1 |
| AndroidX Core / Activity / Lifecycle | 1.20.0 / 1.13.1 / 2.11.1 |
| Coroutines | 1.11.0 |
| CameraX, ZXing `core` (reading a QR code, without Google's services) | 1.7.0, 3.6.0 |
| Tests: JUnit / Robolectric / AndroidX Test runner and rules / `ext:junit` | 4.13.2 / 4.18.1 / 1.7.0 / 1.3.0 |
| `cargo-ndk` | 4.1.2 |

`compileSdk` 37.1, `minSdk` 26, NDK 28.2.13676358, Java 21 (Android Studio's own). All present on the owner's PC under `E:\Android` except `cargo-ndk` and the 37.1 platform, which FND-06 installs. The NDK's `clang` also builds SQLite for the browser; `tools/enter` finds it.
