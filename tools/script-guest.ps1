# Builds the script engine (crates/au-script/guest) into crates/au-script/guest.wasm, which is in the repository.
# Only needed after a change in there. Everybody else compiles without a C compiler for WebAssembly.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
& "$PSScriptRoot/enter.ps1" | Out-Null
$guest = "$root/crates/au-script/guest"
$out = "$env:CARGO_TARGET_DIR/script-guest"
$ndk = "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64".Replace('\', '/')
if (!$env:CC_wasm32_unknown_unknown) { $env:CC_wasm32_unknown_unknown = "$ndk/bin/clang.exe" }
if (!$env:AR_wasm32_unknown_unknown) { $env:AR_wasm32_unknown_unknown = "$ndk/bin/llvm-ar.exe" }

# Clang cannot use the verbatim Windows paths of the registry, so it gets copies of the headers.
$metadata = & cargo metadata --manifest-path "$guest/Cargo.toml" --format-version 1 --filter-platform wasm32-unknown-unknown | ConvertFrom-Json
if ($LASTEXITCODE) { throw 'Cannot find the headers of QuickJS' }
$sys = Split-Path -Parent ($metadata.packages | Where-Object name -eq rquickjs-sys).manifest_path
foreach ($folder in 'vendor/wasi-libc', 'wasm-shim') {
    New-Item -ItemType Directory -Force -Path "$out/$folder" | Out-Null
    Copy-Item -LiteralPath "$sys/$folder/include" -Destination "$out/$folder" -Recurse -Force
}
$path = $out.Replace('\', '/')
$env:CFLAGS_wasm32_unknown_unknown = "-isystem$path/vendor/wasi-libc/include -isystem$path/wasm-shim/include -ffile-prefix-map=$out=/build"
# 64 MiB is the most any script may have. The host lowers it for each one.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' }
$env:CARGO_ENCODED_RUSTFLAGS = @(
    '-C', 'link-arg=--max-memory=67108864',
    "--remap-path-prefix=$cargoHome=/cargo",
    "--remap-path-prefix=$root=/aurestia",
    "--remap-path-prefix=$out=/build"
) -join [char]31
$env:CARGO_TARGET_DIR = "$out/target"
& cargo build --locked --release --target wasm32-unknown-unknown --manifest-path "$guest/Cargo.toml"
if ($LASTEXITCODE) { throw 'Cannot build the script engine' }
Copy-Item -LiteralPath "$out/target/wasm32-unknown-unknown/release/au_script_guest.wasm" -Destination "$root/crates/au-script/guest.wasm"
Get-Item "$root/crates/au-script/guest.wasm" | Select-Object Length
