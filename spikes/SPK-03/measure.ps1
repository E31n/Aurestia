<# Run in a fresh PowerShell from the repository root. The report lists the two extra tools. #>
param(
    [Parameter(Mandatory)][string]$WasmBindgen,
    [Parameter(Mandatory)][string]$LibClang
)
$ErrorActionPreference = 'Stop'
& ./tools/enter.ps1 -LowMemory
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
$projects = Split-Path -Parent $env:CARGO_TARGET_DIR
$scratchRoot = Join-Path $projects 'au-tmp'
$name = "SPK-03-$([guid]::NewGuid().ToString('N'))"
$scratch = (New-Item -ItemType Directory -Path (Join-Path $scratchRoot $name)).FullName
$env:TEMP = $env:TMP = $scratch
$ndk = "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64".Replace('\', '/')

function Invoke-SpikeCargo {
    & cargo @args
    if ($LASTEXITCODE) { throw "cargo $($args[0]) failed with exit code $LASTEXITCODE" }
}

function Build-SpikeModule([string]$Engine, [string]$Target, [string]$Output) {
    $options = @('build', '--lib', '--release', '--locked', '--manifest-path', $manifest, '--no-default-features')
    if ($Engine -ne 'base') { $options += @('--features', $Engine) }
    if ($Target) { $options += @('--target', $Target) }
    Invoke-SpikeCargo @options
    $file = Join-Path (Join-Path $env:CARGO_TARGET_DIR $Target) "release/$Output"
    (Get-Item -LiteralPath $file).Length
}

try {
    if ((& $WasmBindgen --version) -ne 'wasm-bindgen 0.2.130') { throw 'Need wasm-bindgen 0.2.130' }
    if (!(Test-Path -LiteralPath "$LibClang/libclang.dll")) { throw 'Need the directory containing libclang.dll' }
    $env:LIBCLANG_PATH = $LibClang
    $env:CC_aarch64_linux_android = "$ndk/bin/clang.exe"
    $env:AR_aarch64_linux_android = "$ndk/bin/llvm-ar.exe"
    $env:CFLAGS_aarch64_linux_android = '--target=aarch64-linux-android26'
    $env:BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android = "--target=aarch64-linux-android26 --sysroot=$ndk/sysroot -resource-dir=$ndk/lib/clang/19"
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndk/bin/aarch64-linux-android26-clang.cmd"
    # Cap the whole module. The C allocator undercounts large blocks on wasm32-unknown-unknown.
    $env:CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS = '--cfg getrandom_backend="wasm_js" -C link-arg=--max-memory=16777216'
    $wasmTarget = 'wasm32-unknown-unknown'
    $wasm = "$env:CARGO_TARGET_DIR/$wasmTarget/release/spk03.wasm"
    $env:SPK03_GUEST = "$scratch/quickjs.wasm"

    # NDK Clang keeps the first copy of a duplicate include path, even when that
    # copy has a Windows verbatim prefix it cannot use. Give it distinct directories.
    $metadata = Invoke-SpikeCargo metadata --locked --manifest-path $manifest --format-version 1 --filter-platform $wasmTarget | ConvertFrom-Json
    $sys = Split-Path -Parent ($metadata.packages | Where-Object name -eq 'rquickjs-sys').manifest_path
    Copy-Item -LiteralPath "$sys/vendor/wasi-libc/include" -Destination "$scratch/libc" -Recurse
    Copy-Item -LiteralPath "$sys/wasm-shim/include" -Destination "$scratch/shim" -Recurse
    $normal = $scratch.Replace('\', '/')
    $env:CFLAGS_wasm32_unknown_unknown = "-isystem$normal/libc -isystem$normal/shim"
    $env:CC_wasm32_unknown_unknown = "$ndk/bin/clang.exe"
    $env:AR_wasm32_unknown_unknown = "$ndk/bin/llvm-ar.exe"

    $sizes = foreach ($mode in 'base', 'boa', 'quickjs', 'guest') {
        $windows = Build-SpikeModule $mode '' 'spk03.dll'
        $android = Build-SpikeModule $mode 'aarch64-linux-android' 'libspk03.so'
        $raw = $web = $glue = 0
        if ($mode -ne 'guest') {
            if ($mode -ne 'quickjs') { $env:CC_FORCE_DISABLE = '1' }
            $raw = Build-SpikeModule $mode $wasmTarget 'spk03.wasm'
            $env:CC_FORCE_DISABLE = $null
            $web = $raw
            if ($mode -eq 'boa') {
                & $WasmBindgen $wasm --out-dir $scratch --out-name boa --target web --no-typescript
                if ($LASTEXITCODE) { throw 'wasm-bindgen failed' }
                Copy-Item -LiteralPath "$scratch/boa.js" -Destination "$scratch/boa.mjs"
                $web = (Get-Item -LiteralPath "$scratch/boa_bg.wasm").Length
                $glue = (Get-Item -LiteralPath "$scratch/boa.js").Length
            }
            if ($mode -eq 'quickjs') { Copy-Item -LiteralPath $wasm -Destination $env:SPK03_GUEST }
        }
        [pscustomobject]@{ Engine = $mode; Windows = $windows; Android = $android; RawWasm = $raw; Web = $web; Glue = $glue }
    }
    $sizes | Format-Table -AutoSize | Out-String
    Invoke-SpikeCargo run --release --locked --manifest-path $manifest
    $runner = "$env:CARGO_TARGET_DIR/release/spk03-run.exe"
    Write-Output 'Node / Boa'
    & $runner --node boa "$scratch/boa.mjs"
    if ($LASTEXITCODE) { throw 'Node / Boa failed' }
    Write-Output 'Node / QuickJS'
    $results = & $runner --node quickjs $env:SPK03_GUEST
    if ($LASTEXITCODE) { throw 'Node / QuickJS failed' }
    $results
    $webCases = @{}
    $results | ConvertFrom-Csv -Delimiter "`t" | ForEach-Object { $webCases[$_.case] = $_ }
    if ($webCases['under'].result -ne 'returned' -or $webCases['over'].result -ne 'exception') {
        throw 'The browser must allow 2 x 6 MiB and refuse 2 x 9 MiB'
    }
    Invoke-SpikeCargo run --release --locked --manifest-path $manifest --no-default-features --features guest '--' --guest
} finally {
    $resolved = (Resolve-Path -LiteralPath $scratch).ProviderPath
    $expected = Join-Path (Resolve-Path -LiteralPath $scratchRoot).ProviderPath $name
    $items = @(Get-Item -LiteralPath $resolved) + @(Get-ChildItem -LiteralPath $resolved -Recurse -Force)
    if ($resolved -ne $expected -or ($items | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint })) {
        throw 'Unexpected scratch location or link, refusing cleanup'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
