# Build one stripped library at a time, never a DLL containing all policies.
[CmdletBinding()]
param(
    [ValidateSet('epoch','fuel','both')][string[]]$Policies = @('epoch','fuel','both')
)
$ErrorActionPreference = 'Stop'
& ./tools/enter.ps1 -LowMemory | Out-Host
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
$saved = [Environment]::GetEnvironmentVariables()
$root = Join-Path (Split-Path -Parent $env:CARGO_TARGET_DIR) 'au-tmp'
$name = 'SPK-03-' + [guid]::NewGuid().ToString('N')
$scratch = (New-Item -ItemType Directory -Path (Join-Path $root $name)).FullName
$env:TEMP = $env:TMP = $scratch
$ndk = "$env:ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64".Replace('\','/')

function Build-SpikeLibrary([string]$Target, [string]$Policy) {
    $flags = @('--manifest-path', $manifest, '--locked', '--no-default-features')
    $suffix = '.dll'
    if ($Target -eq 'aarch64-linux-android') {
        $flags += @('--target', $Target)
        $suffix = '.so'
    } elseif ($Target -eq 'wasm32-unknown-unknown') {
        $flags += @('--target', $Target)
        $suffix = '.wasm'
    }
    if ($Policy -ne 'base') {
        $flags += @('--features', $Policy)
        $graph = & cargo tree @flags --edges normal,features
        if ($LASTEXITCODE -or ($graph -match 'wasmtime-internal-cranelift|cranelift-codegen|rquickjs-sys')) {
            throw 'Unexpected compiler or native engine in the application'
        }
    }
    $free = (Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory
    Write-Verbose "$Target $Policy, $free KiB physical memory free"
    $events = & cargo build @flags --release --lib -j 2 --message-format=json-render-diagnostics
    if ($LASTEXITCODE) { throw "$Target $Policy failed to link" }
    $records = $events | ForEach-Object { $_ | ConvertFrom-Json }
    $library = ($records | Where-Object {
        $_.reason -eq 'compiler-artifact' -and $_.target.name -eq 'spk03'
    }).filenames | Where-Object { $_.EndsWith($suffix) }
    if ($suffix -eq '.so') {
        $elf = & "$ndk/bin/llvm-readelf.exe" -h --dyn-syms $library
        if ($LASTEXITCODE -or !($elf -match 'Machine:\s+AArch64') -or
            !($elf -match 'spk_step') -or ($elf -match 'UND\s+wasmtime_')) { throw 'Invalid arm64 library' }
    }
    $bytes = (Get-Item -LiteralPath $library).Length
    $compiled = 0
    if ($Policy -ne 'base') {
        $out = ($records | Where-Object {
            $_.reason -eq 'build-script-executed' -and $_.package_id -match 'spk03'
        }).out_dir
        $compiled = (Get-Item -LiteralPath "$out/$Policy.cwasm").Length
        $guest = Get-Item -LiteralPath "$out/guest.wasm"
        $hash = (Get-FileHash -LiteralPath $guest.FullName -Algorithm SHA256).Hash
        if ($script:guestHash -and $script:guestHash -ne $hash) { throw 'Guests differ across builds' }
        $script:guestHash = $hash
        $script:guestBytes = $guest.Length
    }
    [pscustomobject]@{ Bytes=$bytes; Embedded=$compiled }
}

try {
    $env:CC_aarch64_linux_android = "$ndk/bin/clang.exe"
    $env:AR_aarch64_linux_android = "$ndk/bin/llvm-ar.exe"
    $env:CFLAGS_aarch64_linux_android = '--target=aarch64-linux-android26'
    $env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = "$ndk/bin/aarch64-linux-android26-clang.cmd"
    $env:CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS = '-C link-arg=--max-memory=16777216'
    "target`tpolicy`tlink`tbase_B`tfile_B`tembedded_B`tadded_B`tcompanion_B"
    foreach ($target in 'x86_64-pc-windows-msvc','aarch64-linux-android') {
        $base = (Build-SpikeLibrary $target 'base').Bytes
        foreach ($policy in $Policies) {
            $size = Build-SpikeLibrary $target $policy
            "$target`t$policy`tok`t$base`t$($size.Bytes)`t$($size.Embedded)`t$($size.Bytes - $base)`t0"
        }
    }
    $base = (Build-SpikeLibrary 'wasm32-unknown-unknown' 'base').Bytes
    "wasm32-unknown-unknown`tguest`tok`t$base`t$guestBytes`t0`t$($guestBytes - $base)`t0"
    Write-Verbose "Guest SHA-256 $guestHash"
} finally {
    foreach ($key in @('TEMP','TMP','CC_aarch64_linux_android','AR_aarch64_linux_android',
        'CFLAGS_aarch64_linux_android','CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER',
        'CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS')) {
        [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process')
    }
    $resolved = (Resolve-Path -LiteralPath $scratch).ProviderPath
    $expected = Join-Path (Resolve-Path -LiteralPath $root).ProviderPath $name
    $items = @(Get-Item -LiteralPath $resolved) + @(Get-ChildItem -LiteralPath $resolved -Recurse -Force)
    if ($resolved -ne $expected -or ($items | Where-Object { $_.Attributes -band [IO.FileAttributes]::ReparsePoint })) {
        throw 'Unexpected scratch location or link, refusing cleanup'
    }
    Remove-Item -LiteralPath $resolved -Recurse -Force
}
