<#
Prepares this PowerShell to build Aurestia. Run it in the process that does the work:

    & ./tools/enter.ps1; cargo check

-LowMemory  one build job at a time
-Tools      install what is missing, in the versions of plan/dependencies.md
-Json       print what was found as JSON

Your own settings win: AU_TARGET_DIR, AU_VCVARS, AU_MIN_FREE_GB, ANDROID_HOME, ANDROID_NDK_HOME, JAVA_HOME.
Works in Windows PowerShell 5.1 and PowerShell 7. On Linux and macOS: . tools/enter.sh
#>
[CmdletBinding()]
param([switch]$LowMemory, [switch]$Tools, [switch]$Json)

$ErrorActionPreference = 'Stop'
$wanted = [ordered]@{ 'trunk' = '0.22.3'; 'wasm-pack' = '0.15.2'; 'cargo-deny' = '0.22.3'; 'cargo-sweep' = '0.8.0'; 'cargo-ndk' = '4.1.2' }

# Windows PowerShell turns anything a program writes to stderr into an error while 'Stop' is set.
function Invoke-Quietly([scriptblock]$Command) { $ErrorActionPreference = 'Continue'; & $Command 2>$null }

# The user's own folder, else the first default that exists, else nothing. Only Android builds need these, so a stale
# setting is worth a warning and no more.
function Find-Folder([string]$Setting, [string]$Probe, [string[]]$Defaults) {
    $own = [Environment]::GetEnvironmentVariable($Setting)
    if ($own -and !(Test-Path -LiteralPath (Join-Path $own $Probe))) { Write-Warning "$Setting is '$own', but there is no $Probe in it. Looking elsewhere." }
    @($own) + $Defaults | Where-Object { $_ -and (Test-Path -LiteralPath (Join-Path $_ $Probe)) } | Select-Object -First 1
}

# ---- where build output goes: one folder for every worktree --------------------------------------
$root = Split-Path -Parent $PSScriptRoot
$common = Invoke-Quietly { git -C $root rev-parse --path-format=absolute --git-common-dir }
$main = if ($common) { Split-Path -Parent $common } else { $root }
$target = if ($env:AU_TARGET_DIR) { $env:AU_TARGET_DIR } else { Join-Path (Split-Path -Parent $main) 'au-target' }
$target = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($target)
$onSystemDrive = { param($path) [IO.Path]::GetPathRoot($path).TrimEnd('\', '/') -eq $env:SystemDrive }
if ((& $onSystemDrive $target) -and !(& $onSystemDrive $main)) {
    throw "Build output would go to $target. $env:SystemDrive is the system drive and fills up; set AU_TARGET_DIR to a folder on another drive, or remove it."
}

# ---- Visual Studio ---------------------------------------------------------------------------------
function Import-VisualStudio {
    if ($env:AU_VCVARS -and !(Test-Path -LiteralPath $env:AU_VCVARS)) { throw "AU_VCVARS is '$env:AU_VCVARS', but there is no such file." }
    if ($env:VSCMD_ARG_TGT_ARCH -notin $null, '', 'x64') {
        $env:INCLUDE = $env:LIB = $env:LIBPATH = $null      # "Developer PowerShell for VS" is for 32-bit programs unless told otherwise
    } elseif ($env:INCLUDE -and $env:LIB -and $env:VCToolsInstallDir) { return }
    $scripts = @($env:AU_VCVARS)
    $vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
    if (Test-Path -LiteralPath $vswhere) {
        $scripts += Invoke-Quietly { & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath } |
            ForEach-Object { Join-Path $_ 'VC\Auxiliary\Build\vcvarsall.bat' }
    }
    $scripts += 'E:\Visual Studio 2022\VC\Auxiliary\Build\vcvarsall.bat'      # the owner's, which vswhere does not know
    $script = $scripts | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
    if (!$script) { throw 'No Visual Studio with C++ found. Install the "Desktop development with C++" tools, or set AU_VCVARS to vcvarsall.bat.' }

    $names = 'INCLUDE|LIB|LIBPATH|VSINSTALLDIR|VCINSTALLDIR|VCToolsInstallDir|VCToolsVersion|VisualStudioVersion|VSCMD_ARG_TGT_ARCH|WindowsSdkDir|WindowsSDKVersion|WindowsSDKLibVersion|WindowsSdkVerBinPath|UniversalCRTSdkDir|UCRTVersion'
    cmd /d /c "`"$script`" x64 >nul 2>&1 && set" | ForEach-Object {
        $name, $value = $_ -split '=', 2
        if ($name -match "^($names)$") { Set-Item "env:$name" $value }
    }
    if (!$env:INCLUDE -or !$env:LIB) { throw "$script did not set up the C++ tools. Run it in a command prompt to see why." }
}
Import-VisualStudio

# Visual Studio first, anything called usr\bin last: Git's link.exe must not win, but git push needs its helpers.
$first = @(
    if ($env:VCToolsInstallDir) { Join-Path $env:VCToolsInstallDir 'bin\HostX64\x64' }
    if ($env:WindowsSdkVerBinPath) { Join-Path $env:WindowsSdkVerBinPath 'x64' }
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

# ---- Android, when it is there -----------------------------------------------------------------------
$android = Find-Folder 'ANDROID_HOME' 'platform-tools' @($env:ANDROID_SDK_ROOT, 'E:\Android\Sdk', "$env:LOCALAPPDATA\Android\Sdk")
$newestNdk = if ($android) {
    Get-ChildItem -Directory (Join-Path $android 'ndk') -ErrorAction SilentlyContinue | Where-Object { $_.Name -match '^\d+(\.\d+)+$' } |
        Sort-Object { [version]$_.Name } | Select-Object -Last 1 | ForEach-Object FullName
}
$ndk = Find-Folder 'ANDROID_NDK_HOME' 'source.properties' @($newestNdk)
$java = Find-Folder 'JAVA_HOME' 'bin\java.exe' @('E:\Android\Android Studio\jbr', "$env:ProgramFiles\Android\Android Studio\jbr")

$env:CARGO_TARGET_DIR = $target
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:CARGO_PROFILE_TEST_DEBUG = '0'
$env:CARGO_BUILD_JOBS = if ($LowMemory) { '1' } else { '4' }
$env:ANDROID_HOME, $env:ANDROID_NDK_HOME, $env:JAVA_HOME = $android, $ndk, $java

# ---- helper programs ---------------------------------------------------------------------------------
function Get-MissingTools {
    $have = Invoke-Quietly { cargo install --list } | Where-Object { $_ -match '^([\w-]+) v([\d.]+)' } | ForEach-Object { "$($Matches[1]) $($Matches[2])" }
    $wanted.Keys | Where-Object { "$_ $($wanted[$_])" -notin $have }
}
function Install-Part([string]$What, [scriptblock]$Command) {
    $ErrorActionPreference = 'Continue'      # progress goes to stderr
    & $Command
    if ($LASTEXITCODE) { throw "Installing $What failed with code $LASTEXITCODE. The reason is above." }
}
if ($Tools) {
    Push-Location $root
    try {
        Install-Part 'the Rust toolchain' { rustup toolchain install }      # what rust-toolchain.toml asks for
        foreach ($name in Get-MissingTools) {
            Install-Part $name { cargo install --locked --target-dir "$target\helper-build" "$name@$($wanted[$name])" }
        }
    } finally {
        Pop-Location
        Remove-Item -Recurse -Force "$target\helper-build" -ErrorAction SilentlyContinue
    }
}
$missing = @(Get-MissingTools)

# ---- room on the drives ------------------------------------------------------------------------------
$limit = if ($env:AU_MIN_FREE_GB) { [double]$env:AU_MIN_FREE_GB } else { 5 }
$folders = [ordered]@{
    'the build output' = $target
    "Cargo's downloads" = $(if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME '.cargo' })
    "Gradle's downloads" = $(if ($env:GRADLE_USER_HOME) { $env:GRADLE_USER_HOME } else { Join-Path $HOME '.gradle' })
}
$free = @{}
foreach ($drive in $folders.Values | ForEach-Object { [IO.Path]::GetPathRoot($_) } | Where-Object { $_ -match '^[a-z]:' } | Sort-Object -Unique) {
    $free[$drive] = [Math]::Round(([IO.DriveInfo]$drive).AvailableFreeSpace / 1GB, 1)
    if ($free[$drive] -ge $limit) { continue }
    $holds = ($folders.Keys | Where-Object { [IO.Path]::GetPathRoot($folders[$_]) -eq $drive }) -join ' and '
    Write-Warning ("$drive has only $($free[$drive]) GB free. It holds $holds. To move the downloads to another drive: " +
        '[Environment]::SetEnvironmentVariable("CARGO_HOME", "D:\cache\cargo", "User"), the same with GRADLE_USER_HOME, then open a new shell.')
}

if ($Json) {
    [ordered]@{ root = $root; main = $main; target = $target; link = $link; android = $android; ndk = $ndk; java = $java; missingTools = $missing } | ConvertTo-Json -Compress
} else {
    $room = $free[[IO.Path]::GetPathRoot($target)]
    "Aurestia builds into $target$(if ($null -ne $room) { " ($room GB free)" })." + $(if ($missing) { " Missing: $(($missing | ForEach-Object { "$_ $($wanted[$_])" }) -join ', '). To install: ./tools/enter.ps1 -Tools" })
}
