# Aurestia in a browser

Serve `dist/` at the origin root over HTTPS or on loopback. The page, library worker and audio worker instantiate the same stable Rust module. They have separate memories. Only the library worker opens SQLite. The decoder streams stereo samples to the AudioWorklet over its own port. The worklet is included by `au-audio`. No shared memory or cross-origin isolation headers are needed.

## Build and run

Use Rust 1.100 with the `wasm32-unknown-unknown` target, Trunk 0.22.3, wasm-bindgen CLI 0.2.130, Binaryen 134 (`wasm-opt`), Node.js 22 or newer and npm. Run the snippets from the checkout root. The first Cargo invocation after merging must refresh the workspace lockfile for the new web dependencies. The coordinator owns that change.

Web releases also need FFmpeg with the `libwebp` encoder on PATH. The lobby build script converts the fallback PNG into a full-resolution WebP in Cargo's output directory for release Wasm builds. Debug and native builds keep using the source PNG. The initial compressed download must stay under 12 MB.

The release overrides give Trunk the settings of the workspace web profile and keep the Wasm features section for wasm-bindgen. The Node post-build hook packages the icons, workers and offline file list. Keep all generated subdirectories, including `snippets/`.

### PowerShell

~~~powershell
& ./tools/enter.ps1
$common = git rev-parse --path-format=absolute --git-common-dir
$tools = Join-Path (Split-Path -Parent $common) '.tri/.local/tools/web'
if (Test-Path -LiteralPath $tools) {
    $env:PATH = "$tools\trunk;$tools\bindgen;$tools\binaryen\bin;$env:PATH"
}
trunk --version
wasm-bindgen --version
wasm-opt --version
$env:CARGO_PROFILE_RELEASE_OPT_LEVEL = 's'
$env:CARGO_PROFILE_RELEASE_LTO = 'thin'
$env:CARGO_PROFILE_RELEASE_CODEGEN_UNITS = '1'
$env:CARGO_PROFILE_RELEASE_STRIP = 'debuginfo'
Set-Location apps/web
trunk build --release
node size_budget.mjs
Set-Location ../..
cargo run -p aurestia-relay -- --listen 127.0.0.1:7700 --web-dir apps/web/dist
~~~

### Bash

~~~bash
. tools/enter.sh
trunk --version
wasm-bindgen --version
wasm-opt --version
(
  cd apps/web
  export CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_LTO=thin
  export CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 CARGO_PROFILE_RELEASE_STRIP=debuginfo
  trunk build --release && node size_budget.mjs
)
cargo run -p aurestia-relay -- --listen 127.0.0.1:7700 --web-dir apps/web/dist
~~~

Open `http://127.0.0.1:7700/`. To force the fallback renderer, append `?webgl` before the hash. For a static preview while the relay is being integrated, run `node` only for packaging and serve the finished directory with `python -m http.server 7700 --bind 127.0.0.1 --directory apps/web/dist`. A missing host settings file disables folder access.

## Host settings

The relay serves `/aurestia.json`. Only a literal `localFiles: true` enables picking or reading browser folders. The relay switch is `AURESTIA_LOCAL_FILES=on`. A string in `server` pre-fills the address in the HTML sign-in form. Neither value is saved by the service worker. Configured accounts and downloaded songs live in private browser storage. The browser may evict data if it declines persistence. Offline startup requires a completed first service worker installation.

A reverse proxy should forward the origin root, worker scripts, settings and proxy paths to the same relay. Preserve the Wasm and JavaScript MIME types, compression negotiation and range headers. Revalidate `sw.js`, HTML and filenames without hashes. Allow same-origin workers and the blob URL for the worklet. A CORS-enabled music server can be used directly. For a server configured on the relay use the full public URL ending in `/proxy/server/<name>`. A server used directly must allow the player origin and expose `Content-Range` and `Accept-Ranges`.

Press Tab to expose the HTML player and search. The Sources page also shows a Music controls button if the host suggested a server or enabled folders. The native controls use the same queries and intents as GPUI. The shared shell can read `globalThis.Aurestia.host.localFiles` and `globalThis.Aurestia.host.server` at startup and call `globalThis.Aurestia.pickFolder()` from a gesture when enabled. Its unmodified source picker and onboarding still need to honor those values. Script plugins await a browser runtime in `au-script`. HTTP plugins work through their server address.

The font under `optional/` is loaded by character range. To include Japanese readings, set `AURESTIA_IPADIC` to a directory of built Lindera 7.4.3 IPADIC files and use `trunk build --release --features japanese`. The packager records SHA-256 checksums. The library worker loads these files on demand. The dictionary is not in this checkout. Reindexing previous tracks after the dictionary arrives belongs to APP-04.

## Browser checks

Keep the relay running with folder access off. In a second terminal run the fixture below. It prints a random loopback URL and serves generated test audio. Keep it running throughout the suite. The relay serves the app and the browser contacts the fixture directly. Use a clean origin without another service worker.

PowerShell, terminal two

~~~powershell
& ./tools/enter.ps1
cargo run -p aurestia-web --example fixture
~~~

PowerShell, terminal three

~~~powershell
Set-Location apps/web
$env:AURESTIA_URL = 'http://127.0.0.1:7700'
$env:AURESTIA_FIXTURE = Read-Host 'Fixture URL'
npm install
npx playwright install firefox
npx playwright test
~~~

Bash, terminal two

~~~bash
. tools/enter.sh
cargo run -p aurestia-web --example fixture
~~~

Bash, terminal three

~~~bash
cd apps/web
export AURESTIA_URL=http://127.0.0.1:7700
read -r -p 'Fixture URL ' AURESTIA_FIXTURE
export AURESTIA_FIXTURE
npm install
npx playwright install firefox
npx playwright test
~~~

Use installed Google Chrome and Playwright Firefox. Each case uses a fresh profile. The suite checks the actual worklet output, a confirmed seek, restoration, takeover, storage failure, host opt-in and offline playback. The size check sums the initial files compressed with Brotli quality 11, with a 12,000,000 byte ceiling. Also try a real phone for touch scrolling, software keyboard composition and lock-screen media controls.
