# Only the build script calls this. The output is always a build artifact.
param([Parameter(Mandatory)][string]$Out)
$ErrorActionPreference = 'Stop'
if ($env:OS -eq 'Windows_NT') {
    & "$PSScriptRoot/../../tools/enter.ps1" -LowMemory
    $ndk = "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64".Replace('\','/')
    if (!$env:CC_wasm32_unknown_unknown) { $env:CC_wasm32_unknown_unknown = "$ndk/bin/clang.exe" }
    if (!$env:AR_wasm32_unknown_unknown) { $env:AR_wasm32_unknown_unknown = "$ndk/bin/llvm-ar.exe" }

    # Give Clang usable include paths distinct from the sys crate's Windows
    # verbatim paths. Neither the registry nor its contents are modified.
    $metadata = & cargo metadata --locked --format-version 1 --filter-platform wasm32-unknown-unknown `
        --no-default-features --features quickjs | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'Cannot find the QuickJS guest headers' }
    $sys = Split-Path -Parent ($metadata.packages | Where-Object name -eq rquickjs-sys).manifest_path
    foreach ($folder in 'vendor/wasi-libc','wasm-shim') {
        $dest = Join-Path $Out $folder
        New-Item -ItemType Directory -Force -Path $dest | Out-Null
        Copy-Item -LiteralPath "$sys/$folder/include" -Destination $dest -Recurse -Force
    }
    $path = $Out.Replace('\','/')
    $env:CFLAGS_wasm32_unknown_unknown = "-isystem$path/vendor/wasi-libc/include -isystem$path/wasm-shim/include"
}
if (!$env:CARGO_TARGET_DIR) { throw 'Load the shared build environment first' }
$env:CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS = '-C link-arg=--max-memory=16777216'
& cargo build --locked --profile widget --target wasm32-unknown-unknown --lib --no-default-features --features quickjs -j 1
if ($LASTEXITCODE) { throw 'Cannot build the QuickJS guest' }
Copy-Item -LiteralPath "$env:CARGO_TARGET_DIR/wasm32-unknown-unknown/widget/spk03.wasm" -Destination "$Out/guest.wasm"
