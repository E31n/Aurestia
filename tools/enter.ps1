<#
Prepares this PowerShell to build Aurestia. Run it in the process that does the work:

    & ./tools/enter.ps1; cargo check

-LowMemory  one build job at a time
-Tools      install what is missing, in the versions of plan/dependencies.md
-Json       print what was found as JSON

Your own settings win: AU_TARGET_DIR, AU_VCVARS, AU_MIN_FREE_GB, ANDROID_HOME, ANDROID_NDK_HOME, JAVA_HOME,
AU_LLVM_BIN, LIBCLANG_PATH, CC_wasm32_unknown_unknown, AR_wasm32_unknown_unknown.
Works in Windows PowerShell 5.1 and PowerShell 7. On Linux and macOS: . tools/enter.sh
#>
[CmdletBinding()]
param([switch]$LowMemory, [switch]$Tools, [switch]$Json)

$ErrorActionPreference = 'Stop'
$wanted = [ordered]@{ 'trunk' = '0.22.3'; 'wasm-pack' = '0.15.2'; 'cargo-deny' = '0.22.3'; 'cargo-sweep' = '0.8.0'; 'cargo-ndk' = '4.1.2' }

# Windows PowerShell turns anything a program writes to stderr into an error while 'Stop' is set.
function Invoke-Quietly([scriptblock]$Command) { $ErrorActionPreference = 'Continue'; & $Command 2>$null }

# With -Json, another program reads the output, so warnings become part of the answer.
$warnings = @()
function Add-Warning([string]$Text) { $script:warnings += $Text; if (!$Json) { Write-Warning $Text } }

# The user's own setting. Quotes around a path are a common slip and mean nothing.
function Get-Setting([string]$Name) { "$([Environment]::GetEnvironmentVariable($Name))".Trim(' "') }

# Unlike Test-Path and Join-Path, this also answers for absent drives.
function Test-Any([string]$Path) { [IO.File]::Exists($Path) -or [IO.Directory]::Exists($Path) }

# The user's own folder, else the first default that exists, else nothing. Only Android builds need these, so a stale
# setting is worth a warning and no more.
function Find-Folder([string]$Setting, [string[]]$Probes, [string[]]$Defaults) {
    $own = Get-Setting $Setting
    $fits = { param($folder) $folder -and ($Probes | Where-Object { Test-Any "$folder\$_" }) }
    if ($own -and !(& $fits $own)) { Add-Warning "$Setting is '$own', but there is no $($Probes[0]) in it. Looking elsewhere." }
    @($own) + $Defaults | Where-Object { & $fits $_ } | Select-Object -First 1
}

# ---- where build output goes: one folder for every worktree --------------------------------------
$root = Split-Path -Parent $PSScriptRoot
$common = Invoke-Quietly { git -C $root rev-parse --path-format=absolute --git-common-dir }
$main = if ($common) { Split-Path -Parent $common } else { $root }
# Optional paths shared by this clone's worktrees. Never read executable paths from tracked files.
function Get-LocalPath([string]$Key) {
    if ($common) { Invoke-Quietly { git -C $root config --local --get "aurestia.$Key" } }
}
$target = Get-Setting 'AU_TARGET_DIR'
if (!$target) { $target = Join-Path (Split-Path -Parent $main) 'au-target' }
$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath(($target -replace '^\\\\[?.]\\(?=[a-z]:)'))
$onSystemDrive = { param($path) [IO.Path]::GetPathRoot($path).TrimEnd('\', '/') -eq $env:SystemDrive }
if ((& $onSystemDrive $target) -and !(& $onSystemDrive $main)) {
    throw "Build output would go to $target. $env:SystemDrive is the system drive and fills up; set AU_TARGET_DIR to a folder on another drive, or remove it."
}

# ---- Visual Studio ---------------------------------------------------------------------------------
function Test-VisualStudio {
    if (!$env:VCToolsInstallDir) { return $false }
    foreach ($file in 'kernel32.lib', 'ucrt.lib', 'msvcrt.lib', 'windows.h', 'stdio.h', 'vcruntime.h') {
        $isLibrary = $file -like '*.lib'
        $folders = $(if ($isLibrary) { "$env:LIB" } else { "$env:INCLUDE" }).Split(';')
        $first = $folders | Where-Object { [IO.File]::Exists("$_\$file") } | Select-Object -First 1      # the one the linker takes
        if (!$first -or ($isLibrary -and $first -notmatch '\\x64\\?$')) { return $false }
    }
    $true
}
function Import-VisualStudio {
    $own = Get-Setting 'AU_VCVARS'
    if ($own -and !(Test-Any $own)) { throw "AU_VCVARS is '$own', but there is no such file." }
    if ($env:VSCMD_ARG_TGT_ARCH -notin $null, '', 'x64') {
        $env:INCLUDE = $env:LIB = $env:LIBPATH = $null      # "Developer PowerShell for VS" is for 32-bit programs unless told otherwise
    } elseif (!$own -and (Test-VisualStudio)) { return }
    $scripts = @(
        if ($own) { $own }
        Get-LocalPath 'vcvars'
        if ($env:VSINSTALLDIR) { "$env:VSINSTALLDIR\VC\Auxiliary\Build\vcvarsall.bat" }
    )
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (!(Test-Any $vswhere)) {
        $vswhere = (Get-Command vswhere.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
    }
    if (Test-Any $vswhere) {
        $scripts += Invoke-Quietly { & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath } |
            ForEach-Object { Join-Path $_ 'VC\Auxiliary\Build\vcvarsall.bat' }
    }
    $script = $scripts | Where-Object { $_ -and [IO.File]::Exists($_) } | Select-Object -First 1
    if (!$script) { throw 'No Visual Studio with C++ found. Install the "Desktop development with C++" tools, or set AU_VCVARS to vcvarsall.bat.' }

    $names = 'INCLUDE|LIB|LIBPATH|VSINSTALLDIR|VCINSTALLDIR|VCToolsInstallDir|VCToolsVersion|VisualStudioVersion|VSCMD_ARG_TGT_ARCH|WindowsSdkDir|WindowsSDKVersion|WindowsSDKLibVersion|WindowsSdkVerBinPath|UniversalCRTSdkDir|UCRTVersion'
    cmd /d /c "`"$script`" x64 >nul 2>&1 && set" | ForEach-Object {
        $name, $value = $_ -split '=', 2
        if ($name -match "^($names)$") { Set-Item "env:$name" $value }
    }
    if (!(Test-VisualStudio)) { throw "$script did not set up the C++ tools. Run it in a command prompt to see why." }
}
Import-VisualStudio

# ---- Android, when it is there -----------------------------------------------------------------------
$android = Find-Folder 'ANDROID_HOME' 'platform-tools', 'ndk', 'cmdline-tools' @(
    Get-Setting 'ANDROID_SDK_ROOT'
    Get-LocalPath 'androidSdk'
    if ($env:LOCALAPPDATA) { "$env:LOCALAPPDATA\Android\Sdk" }
)
$ndks = if ($android) {
    Get-ChildItem -Directory -LiteralPath "$android\ndk" -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^\d+(\.\d+){1,3}$' } |
        Sort-Object { [version]$_.Name } -Descending | ForEach-Object FullName
}
$ndk = Find-Folder 'ANDROID_NDK_HOME' 'source.properties' $ndks
$java = Find-Folder 'JAVA_HOME' 'bin\java.exe' @(
    "$env:ProgramFiles\Android\Android Studio\jbr"
    Get-Command javac.exe -CommandType Application -All -ErrorAction SilentlyContinue |
        Where-Object { $_.Source -like '*\bin\javac.exe' } |
        ForEach-Object { Split-Path -Parent (Split-Path -Parent $_.Source) }
)

# ---- LLVM for WebAssembly (SQLite) and command-line tools ----------------------------------------------
# The NDK ships a host clang. Its compiler is for the browser here. Windows builds still use MSVC.
function Find-LlvmBin {
    $own = Get-Setting 'AU_LLVM_BIN'
    $candidates = @(
        if ($own) { $own }
        "$env:ProgramFiles\LLVM\bin"
        if ($ndk) { "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin" }
        Get-Command clang.exe -CommandType Application -All -ErrorAction SilentlyContinue | ForEach-Object { Split-Path -Parent $_.Source }
    )
    foreach ($bin in $candidates) {
        if ([IO.File]::Exists("$bin\clang.exe") -and [IO.File]::Exists("$bin\llvm-ar.exe")) {
            $targets = Invoke-Quietly { & "$bin\clang.exe" --print-targets }
            if ($targets -match '^\s*wasm32\s') { return [IO.Path]::GetFullPath($bin).TrimEnd('\') }
        }
        if ($bin -eq $own) { Add-Warning "AU_LLVM_BIN is '$own'. Looking elsewhere for clang with wasm32 and llvm-ar." }
    }
}
$llvm = Find-LlvmBin
$env:AU_LLVM_BIN = $llvm
if ($llvm) {
    if (!(Get-Setting 'CC_wasm32_unknown_unknown')) { $env:CC_wasm32_unknown_unknown = "$llvm\clang.exe" }
    if (!(Get-Setting 'AR_wasm32_unknown_unknown')) { $env:AR_wasm32_unknown_unknown = "$llvm\llvm-ar.exe" }
}

# Bindgen loads a host DLL. The Android compiler and the 32-bit SDK tools cannot supply it.
# Look in the main checkout so all linked worktrees share one optional installation.
if (!(Get-Setting 'LIBCLANG_PATH')) {
    $localClang = "$main\.tri\.local\tools\libclang\clang\native"
    $dll = @($llvm, $localClang) |
        Where-Object { $_ -and [IO.File]::Exists("$_\libclang.dll") } | Select-Object -First 1
    # PowerShell 7.5+ turns an empty pipeline assigned to an environment variable into an empty string.
    if ($dll) { $env:LIBCLANG_PATH = $dll } else { $env:LIBCLANG_PATH = $null }
}

# Visual Studio first, anything called usr\bin last: Git's link.exe must not win, but git push needs its helpers.
$first = @(
    if ($env:VCToolsInstallDir) { Join-Path $env:VCToolsInstallDir 'bin\HostX64\x64' }
    if ($env:WindowsSdkVerBinPath) { Join-Path $env:WindowsSdkVerBinPath 'x64' }
    if ($llvm) { $llvm }
)
$seen = @{}; $front = @(); $back = @()
foreach ($dir in $first + $env:PATH.Split(';')) {
    $key = $dir.Trim().TrimEnd('\', '/').ToLowerInvariant()
    if (!$key -or $seen[$key]) { continue }
    $seen[$key] = $true
    if ($key -match '[\\/]usr[\\/]bin$') { $back += $dir } else { $front += $dir }
}
$env:PATH = ($front + $back) -join ';'
$link = (Get-Command link.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if ($link -notmatch '\\VC\\Tools\\MSVC\\') { throw "The linker on PATH is '$link', not Visual Studio's." }
if (!(Get-Command cargo -ErrorAction SilentlyContinue)) { throw 'cargo is not on PATH. Install Rust from https://rustup.rs' }

$env:CARGO_TARGET_DIR = $target
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
$env:CARGO_BUILD_JOBS = if ($LowMemory) { '1' } else { '4' }
$env:ANDROID_HOME, $env:ANDROID_NDK_HOME, $env:JAVA_HOME = $android, $ndk, $java

# ---- helper programs ---------------------------------------------------------------------------------
function Get-MissingTools {
    $have = Invoke-Quietly { cargo install --list } | Where-Object { $_ -match '^([\w-]+) v([^\s:]+)' } | ForEach-Object { "$($Matches[1]) $($Matches[2])" }
    $wanted.Keys | Where-Object { "$_ $($wanted[$_])" -notin $have }
}
function Install-Part([string]$What, [scriptblock]$Command) {
    $ErrorActionPreference = 'Continue'      # progress goes to stderr
    & $Command
    if ($LASTEXITCODE) { throw "Installing $What failed with code $LASTEXITCODE. The reason is above." }
}
if ($Tools) {
    $build = "$target\helper-build-$([guid]::NewGuid().ToString('N'))"      # its own folder: the clean-up must not touch another installation
    Push-Location $root
    try {
        Install-Part 'the Rust toolchain' { rustup toolchain install }      # what rust-toolchain.toml asks for
        foreach ($name in Get-MissingTools) {
            Install-Part $name { cargo install --locked --target-dir $build "$name@$($wanted[$name])" }
        }
    } finally {
        Pop-Location
        if (Test-Any $build) { Remove-Item -Recurse -Force -LiteralPath $build }
    }
}
$missing = @(Get-MissingTools)

# ---- room on the drives ------------------------------------------------------------------------------
$limit = if ($env:AU_MIN_FREE_GB) { [double]$env:AU_MIN_FREE_GB } else { 5 }
$folders = [ordered]@{
    'the build output' = $target
    "Cargo's downloads" = $(if ($own = Get-Setting 'CARGO_HOME') { $own } else { Join-Path $HOME '.cargo' })
    "Gradle's downloads" = $(if ($own = Get-Setting 'GRADLE_USER_HOME') { $own } else { Join-Path $HOME '.gradle' })
}
$free = @{}
foreach ($drive in $folders.Values | ForEach-Object { [IO.Path]::GetPathRoot($_) } | Where-Object { $_ -match '^[a-z]:' } | Sort-Object -Unique) {
    try { $free[$drive] = [Math]::Round(([IO.DriveInfo]$drive).AvailableFreeSpace / 1GB, 1) } catch { continue }      # no such drive
    if ($free[$drive] -ge $limit) { continue }
    $holds = ($folders.Keys | Where-Object { [IO.Path]::GetPathRoot($folders[$_]) -eq $drive }) -join ' and '
    Add-Warning ("$drive has only $($free[$drive]) GB free. It holds $holds. " +
        'Set CARGO_HOME and GRADLE_USER_HOME to cache folders on a drive with more space, then open a new shell.')
}

if ($Json) {
    [ordered]@{ root = $root; main = $main; target = $target; link = $link; android = $android; ndk = $ndk; java = $java; llvmBin = $llvm; libclangPath = $env:LIBCLANG_PATH; missingTools = $missing; warnings = $warnings } | ConvertTo-Json -Compress
} else {
    if ($llvm) { "LLVM tools in $llvm" }
    if ($env:LIBCLANG_PATH) { "LIBCLANG_PATH=$env:LIBCLANG_PATH" }
    $room = $free[[IO.Path]::GetPathRoot($target)]
    "Aurestia builds into $target$(if ($null -ne $room) { " ($room GB free)" })." + $(if ($missing) { " Missing: $(($missing | ForEach-Object { "$_ $($wanted[$_])" }) -join ', '). To install: ./tools/enter.ps1 -Tools" })
}
