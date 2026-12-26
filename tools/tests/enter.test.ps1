<#
Tests for tools/enter.ps1 and tools/enter.sh:
    powershell -NoProfile -File tools/tests/enter.test.ps1 [-Only is_idempotent] [-Shell pwsh]

Every case runs in a fresh PowerShell that looks like one started from Git Bash: no Visual Studio
variables, and Git's own link.exe first on PATH. Without -Shell, both PowerShell versions are tested.
#>
param([string[]]$Only, [string[]]$Shell, [int]$AtOnce = [Math]::Max(2, [Environment]::ProcessorCount / 2))
$ErrorActionPreference = 'Stop'
$root = (Get-Item -LiteralPath $PSScriptRoot).Parent.Parent.FullName

$cases = [ordered]@{}

$cases.links_a_build_script = {
    & ./tools/enter.ps1 | Out-Null
    $dir = Join-Path $env:CARGO_TARGET_DIR "enter-test-$PID"
    try {
        New-Item -ItemType Directory -Force "$dir/src" | Out-Null
        Copy-Item rust-toolchain.toml $dir
        Set-Content "$dir/Cargo.toml" "[package]`nname = `"enter-test`"`nversion = `"0.0.0`"`nedition = `"2024`"`n[workspace]"
        Set-Content "$dir/build.rs" 'fn main() { println!("cargo::rerun-if-changed=build.rs"); }'
        Set-Content "$dir/src/lib.rs" ''
        Set-Location $dir
        cargo check --offline --quiet --target-dir "$dir/target"
        Assert ($LASTEXITCODE -eq 0) "cargo check ended with $LASTEXITCODE"
    } finally {
        Set-Location $root
        Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue
    }
}
$cases.git_link_does_not_win = {
    $before = (Get-Command link.exe).Source
    & ./tools/enter.ps1 | Out-Null
    $after = (Get-Command link.exe).Source
    Assert ($before -match '\\usr\\bin\\') "the case needs Git's link.exe first, found $before"
    Assert ($after -match '\\VC\\Tools\\MSVC\\') "link.exe is $after"
}
$cases.a_32_bit_developer_shell_becomes_64_bit = {
    & ./tools/enter.ps1 | Out-Null
    # "Developer PowerShell for VS" starts like this: ready for C++, but for 32-bit programs.
    $env:LIB = $env:LIB -replace '\\x64', '\x86'
    $env:VSCMD_ARG_TGT_ARCH = 'x86'
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:LIB -match '\\x64' -and $env:LIB -notmatch '\\x86' -and $env:VSCMD_ARG_TGT_ARCH -eq 'x64') "LIB is $env:LIB"
}
$cases.half_prepared_shell_is_completed = {
    $env:INCLUDE = $env:LIB = "$root\left\over"      # some programs leave these behind without the rest of Visual Studio
    & ./tools/enter.ps1 | Out-Null
    Assert ((Get-Command link.exe).Source -match '\\VC\\Tools\\MSVC\\' -and $env:LIB -match '\\um\\x64') "LIB is $env:LIB"
    $env:LIB = ($env:LIB.Split(';') | Where-Object { $_ -notmatch '\\um\\x64' }) -join ';'
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:LIB -match '\\um\\x64') "the Windows libraries are still missing: $env:LIB"
    # The linker takes the first library it finds, so the right one further back does not help.
    $env:LIB = ($env:LIB -replace '\\x64', '\x86') + ";$env:LIB"
    & ./tools/enter.ps1 | Out-Null
    $first = $env:LIB.Split(';') | Where-Object { Test-Path "$_\kernel32.lib" } | Select-Object -First 1
    Assert ($first -match '\\x64$') "the linker would take $first"
}
$cases.failed_installs_stop = {
    & ./tools/enter.ps1 | Out-Null
    $fake = Join-Path $env:CARGO_TARGET_DIR "enter-fake-$PID"
    $env:AU_TARGET_DIR = "$fake\build[1]"      # brackets are ordinary letters in a folder name
    $others = "$fake\build[1]\helper-build-other"
    [IO.Directory]::CreateDirectory($others) | Out-Null
    try {
        $env:PATH = "$fake;$env:PATH"
        # A beta is not the version we asked for. A real installation fills the folder it is given (%4).
        Set-Content "$fake/cargo.cmd" "@if `"%2`"==`"--list`" (echo trunk v0.22.3-beta.1:& exit /b 0)`r`n@mkdir `"%~4`"`r`n@exit /b 7"
        foreach ($code in 3, 0) {
            Set-Content "$fake/rustup.cmd" "@exit /b $code"
            $message = try { & ./tools/enter.ps1 -Tools | Out-Null; 'no error' } catch { "$_" }
            $expected = if ($code) { 'Rust toolchain failed with code 3' } else { 'trunk failed with code 7' }
            Assert ($message -match $expected) "expected '$expected', got '$message'"
            $left = [IO.Directory]::GetDirectories("$fake\build[1]")
            Assert ("$left" -eq $others) "the cleanup must remove its own folder and no other. Left: $left"
        }
    } finally { Remove-Item -Recurse -Force -LiteralPath $fake }
}
$cases.llvm_is_visible_in_a_fresh_shell = {
    $env:CC_wasm32_unknown_unknown = $env:AR_wasm32_unknown_unknown = $null
    $facts = & ./tools/enter.ps1 -Json | ConvertFrom-Json
    Assert ([bool]$facts.llvmBin -and $facts.llvmBin -eq $env:AU_LLVM_BIN) "LLVM directory missing in JSON or environment"
    foreach ($tool in 'clang.exe', 'llvm-ar.exe') {
        $where = (Get-Command $tool -CommandType Application | Select-Object -First 1).Source
        Assert ($where -eq "$($facts.llvmBin)\$tool") "wrong $tool on PATH: $where"
    }
    Assert ($env:CC_wasm32_unknown_unknown -eq "$env:AU_LLVM_BIN\clang.exe") "compiler is $env:CC_wasm32_unknown_unknown"
    Assert ($env:AR_wasm32_unknown_unknown -eq "$env:AU_LLVM_BIN\llvm-ar.exe") "archiver is $env:AR_wasm32_unknown_unknown"
    Assert ((Get-Command link.exe).Source -match '\\VC\\Tools\\MSVC\\') 'the Windows linker changed'
    $said = & ./tools/enter.ps1
    Assert ("$said".Contains($facts.llvmBin)) "startup omitted the LLVM location: $said"
}
$cases.libclang_is_a_separate_library = {
    $env:LIBCLANG_PATH = $null
    $facts = & ./tools/enter.ps1 -Json | ConvertFrom-Json
    $cache = Join-Path $facts.main '.tri\.local\tools\libclang\clang\native'
    $expected = @($facts.llvmBin, $cache) | Where-Object { $_ -and [IO.File]::Exists("$_\libclang.dll") } | Select-Object -First 1
    Assert ($env:LIBCLANG_PATH -eq $expected) "bindgen expected '$expected', got '$env:LIBCLANG_PATH'"
    Assert ($facts.libclangPath -eq $expected) "wrong libclang path in JSON: $($facts.libclangPath)"
    if (!$expected) { Assert (!(Test-Path Env:LIBCLANG_PATH)) 'a missing optional DLL must leave LIBCLANG_PATH unset' }
    # The user can select a directory or the full path of the library. Never replace it.
    $env:LIBCLANG_PATH = "$root\my own\libclang.dll"
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:LIBCLANG_PATH -eq "$root\my own\libclang.dll") 'LIBCLANG_PATH was overwritten'
}
$cases.wasm_tools_respect_independent_overrides = {
    $env:CC_wasm32_unknown_unknown = $null
    $env:AR_wasm32_unknown_unknown = "$root\my own\ar.exe"
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:AR_wasm32_unknown_unknown -eq "$root\my own\ar.exe") "archiver overwritten: $env:AR_wasm32_unknown_unknown"
    Assert ([bool]$env:CC_wasm32_unknown_unknown) 'compiler missing'
    $env:AR_wasm32_unknown_unknown = $null
    $env:CC_wasm32_unknown_unknown = "$root\my own\clang.exe"
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:CC_wasm32_unknown_unknown -eq "$root\my own\clang.exe") "compiler overwritten: $env:CC_wasm32_unknown_unknown"
    Assert ([bool]$env:AR_wasm32_unknown_unknown) 'archiver missing'
}
$cases.c_builds_for_the_browser = {
    $env:CC_wasm32_unknown_unknown = $env:AR_wasm32_unknown_unknown = $null
    & ./tools/enter.ps1 | Out-Null
    $dir = Join-Path $env:CARGO_TARGET_DIR "enter-wasm-$PID"
    try {
        New-Item -ItemType Directory -Force $dir | Out-Null
        Set-Content "$dir/one.c" 'int one(void) { return 1; }'
        Assert ([bool]$env:CC_wasm32_unknown_unknown) 'no C compiler for WebAssembly'
        & $env:CC_wasm32_unknown_unknown --target=wasm32-unknown-unknown -c "$dir/one.c" -o "$dir/one.o"
        & $env:AR_wasm32_unknown_unknown rcs "$dir/one.a" "$dir/one.o"
        Assert (Test-Path "$dir/one.a") 'nothing was built'
    } finally { Remove-Item -Recurse -Force $dir -ErrorAction SilentlyContinue }
    $env:CC_wasm32_unknown_unknown = "$root\my own\clang.exe"
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:CC_wasm32_unknown_unknown -eq "$root\my own\clang.exe") "the user's own compiler is ignored: $env:CC_wasm32_unknown_unknown"
}
$cases.git_helpers_stay = {
    & ./tools/enter.ps1 | Out-Null
    Assert ([bool](Get-Command sh.exe -ErrorAction SilentlyContinue)) 'sh.exe is gone from PATH, git push needs it'
}
$cases.system_drive_depends_on_checkout = {
    $main = Split-Path -Parent (git rev-parse --path-format=absolute --git-common-dir)
    if ([IO.Path]::GetPathRoot($main).TrimEnd('\', '/') -eq $env:SystemDrive) {
        $env:AU_TARGET_DIR = Join-Path $main 'au-target'
        & ./tools/enter.ps1 | Out-Null
        Assert ($env:CARGO_TARGET_DIR -eq $env:AU_TARGET_DIR) 'a system-drive checkout needs no second drive'
        return
    }
    foreach ($way in "$env:SystemDrive/x", "\\?\$env:SystemDrive\x", "\\.\$($env:SystemDrive.ToLower())\x") {
        $env:AU_TARGET_DIR = $way
        $message = try { & ./tools/enter.ps1 | Out-Null; 'no error' } catch { "$_" }
        Assert ($message -match [regex]::Escape("$env:SystemDrive\x")) "unclear message for ${way}: $message"
        Assert (!$env:CARGO_TARGET_DIR) "CARGO_TARGET_DIR is $env:CARGO_TARGET_DIR"
    }
    $ErrorActionPreference = 'Continue'
    $said = & (Get-Process -Id $PID).Path -NoProfile -Command '& ./tools/enter.ps1; "built anyway"' 2>&1
    Assert ("$said" -notmatch 'built anyway"?$') 'the next command still ran'
}
$cases.is_idempotent = {
    & ./tools/enter.ps1 | Out-Null
    $path, $include, $lib = $env:PATH, $env:INCLUDE, $env:LIB
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:PATH.Length -eq $path.Length) "PATH went from $($path.Length) to $($env:PATH.Length) characters"
    Assert ($env:PATH -ceq $path -and $env:INCLUDE -ceq $include -and $env:LIB -ceq $lib) 'the second run changed something'
}
$cases.one_target_for_all_worktrees = {
    $main = Split-Path -Parent (git rev-parse --path-format=absolute --git-common-dir)
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:CARGO_TARGET_DIR -eq (Join-Path (Split-Path -Parent $main) 'au-target')) "target is $env:CARGO_TARGET_DIR"
    Assert ("$env:CARGO_INCREMENTAL$env:CARGO_PROFILE_DEV_DEBUG$env:CARGO_PROFILE_TEST_DEBUG" -eq '000') 'incremental files or debug info are on'
    $env:AU_TARGET_DIR = Join-Path (Split-Path -Parent $main) 'elsewhere'
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:CARGO_TARGET_DIR -eq $env:AU_TARGET_DIR) 'AU_TARGET_DIR is ignored'
    $env:AU_TARGET_DIR = '\\server\share\target'
    $said = & ./tools/enter.ps1
    Assert ("$said" -match [regex]::Escape("into $env:AU_TARGET_DIR.")) "for a network folder it said: $said"
}
$cases.low_memory_and_back = {
    & ./tools/enter.ps1 -LowMemory | Out-Null
    Assert ($env:CARGO_BUILD_JOBS -eq '1') "jobs: $env:CARGO_BUILD_JOBS"
    & ./tools/enter.ps1 | Out-Null
    Assert ($env:CARGO_BUILD_JOBS -eq '4') "jobs: $env:CARGO_BUILD_JOBS"
}
$cases.json_says_what_was_found = {
    $said = & ./tools/enter.ps1 -Json
    $facts = "$said" | ConvertFrom-Json
    Assert ($facts.target -eq $env:CARGO_TARGET_DIR -and $facts.link -match 'link\.exe$') "facts: $said"
    foreach ($name in 'android', 'ndk', 'java') {
        if ($facts.$name) { Assert (Test-Path -LiteralPath $facts.$name) "$name points nowhere: $($facts.$name)" }
    }
    Assert ($facts.android -eq $env:ANDROID_HOME -and $facts.ndk -eq $env:ANDROID_NDK_HOME -and $facts.java -eq $env:JAVA_HOME) "facts and variables differ: $said"
    # For another program it is JSON and nothing else, also when there is something to warn about.
    $env:AU_MIN_FREE_GB = '1000000'
    $said = & (Get-Process -Id $PID).Path -NoProfile -ExecutionPolicy Bypass -File ./tools/enter.ps1 -Json
    Assert (("$said" | ConvertFrom-Json).warnings[0] -match 'GB free') "said: $said"
}
$cases.wrong_settings_are_named = {
    $missing = Join-Path $root "missing-tools-$PID"
    $env:AU_VCVARS = "$missing\vcvarsall.bat"
    $message = try { & ./tools/enter.ps1 | Out-Null; 'no error' } catch { "$_" }
    Assert ($message -match 'AU_VCVARS') "AU_VCVARS with a wrong path: $message"
    Remove-Item env:AU_VCVARS
    # Rust builds do not need these two, so they must not stop them.
    $env:ANDROID_HOME = $env:JAVA_HOME = $missing
    $said = & ./tools/enter.ps1 3>&1 | Out-String
    Assert ($said -match 'ANDROID_HOME is' -and $said -match 'JAVA_HOME is') "said: $said"
    Assert ($env:LIB -and $env:ANDROID_HOME -ne $missing -and $env:JAVA_HOME -ne $missing) "left: $env:ANDROID_HOME, $env:JAVA_HOME"
}
$cases.absent_drives_and_quotes_do_not_stop_it = {
    $absent = [char[]](90..71) | Where-Object { !(Test-Path "${_}:\") } | Select-Object -First 1
    $env:ANDROID_HOME = $env:ANDROID_SDK_ROOT = $env:GRADLE_USER_HOME = "${absent}:\sdk"
    $env:ANDROID_NDK_HOME = "${absent}:\ndk"
    $env:JAVA_HOME = '"{0}\Java"' -f $env:ProgramFiles
    & ./tools/enter.ps1 3>&1 | Out-Null
    Assert ($env:LIB -and $env:CARGO_TARGET_DIR -and "$env:ANDROID_HOME$env:ANDROID_NDK_HOME$env:JAVA_HOME" -notmatch "${absent}:|`"") "left: $env:ANDROID_HOME, $env:ANDROID_NDK_HOME, $env:JAVA_HOME"
    # Quotes around a good path are a common slip on Windows. They do not make it wrong.
    $env:GRADLE_USER_HOME = "`"$root`""
    $plain, $env:AU_TARGET_DIR = $env:CARGO_TARGET_DIR, "`"$env:CARGO_TARGET_DIR`""
    & ./tools/enter.ps1 3>&1 | Out-Null
    Assert ($env:CARGO_TARGET_DIR -eq $plain) "target is $env:CARGO_TARGET_DIR"
}
$cases.discovers_tools_in_a_different_checkout = {
    & ./tools/enter.ps1 | Out-Null
    $checkout = Join-Path $env:CARGO_TARGET_DIR "enter portable $PID"
    $sdk = Join-Path $checkout 'custom sdk'
    $jdk = Join-Path $checkout 'custom jdk'
    New-Item -ItemType Directory -Path $checkout | Out-Null
    try {
        [IO.Directory]::CreateDirectory("$checkout\tools") | Out-Null
        Copy-Item -LiteralPath "$root\tools\enter.ps1" -Destination "$checkout\tools"
        [IO.Directory]::CreateDirectory("$sdk\platform-tools") | Out-Null
        [IO.Directory]::CreateDirectory("$jdk\bin") | Out-Null
        foreach ($exe in 'java.exe', 'javac.exe') { [IO.File]::WriteAllText("$jdk\bin\$exe", '') }
        git init -q --object-format=sha256 $checkout
        git -C $checkout config --local aurestia.androidSdk $sdk
        $env:ANDROID_HOME = $env:ANDROID_SDK_ROOT = $env:JAVA_HOME = $null
        $env:VCToolsInstallDir = $null
        $env:PATH = "$jdk\bin;$env:PATH"
        $env:ProgramFiles = $checkout
        $facts = & "$checkout\tools\enter.ps1" -Json | ConvertFrom-Json
        Assert ($facts.android -eq $sdk) "wrong checkout's Android SDK: $($facts.android)"
        Assert ($facts.java -eq $jdk) "JDK on PATH missed: $($facts.java)"
        Assert ($env:VCToolsInstallDir -and $facts.link -match '\\VC\\Tools\\MSVC\\') 'VSINSTALLDIR was missed'
        $env:ANDROID_HOME = $null
        $env:ANDROID_SDK_ROOT = "$checkout\other sdk"
        [IO.Directory]::CreateDirectory("$env:ANDROID_SDK_ROOT\ndk") | Out-Null
        & "$checkout\tools\enter.ps1" | Out-Null
        Assert ($env:ANDROID_HOME -eq $env:ANDROID_SDK_ROOT) 'local config overrode ANDROID_SDK_ROOT'
    } finally { Remove-Item -Recurse -Force -LiteralPath $checkout }
}
$cases.finds_the_newest_complete_ndk = {
    & ./tools/enter.ps1 | Out-Null
    $sdk = "$env:CARGO_TARGET_DIR\enter-sdk[1]-$PID"
    foreach ($folder in 'ndk\9.0.1', 'ndk\28.0.1', 'ndk\99.0.0') { [IO.Directory]::CreateDirectory("$sdk\$folder") | Out-Null }
    try {
        foreach ($version in '9.0.1', '28.0.1') { [IO.File]::WriteAllText("$sdk\ndk\$version\source.properties", '') }
        $env:ANDROID_HOME, $env:ANDROID_NDK_HOME = $sdk, $null
        & ./tools/enter.ps1 | Out-Null
        Assert ($env:ANDROID_NDK_HOME -eq "$sdk\ndk\28.0.1") "NDK is $env:ANDROID_NDK_HOME"
    } finally { Remove-Item -Recurse -Force -LiteralPath $sdk }
}
$cases.warns_when_a_drive_is_nearly_full = {
    $env:AU_MIN_FREE_GB = '1000000'
    $said = & ./tools/enter.ps1 3>&1 | Out-String
    Assert ($said -match 'GB free' -and $said -match 'CARGO_HOME' -and $said -match 'GRADLE_USER_HOME') "said: $said"
}
$cases.tool_versions_match_the_plan = {
    $line = Get-Content plan/dependencies.md | Where-Object { $_ -match '^Tools, installed by' }
    $plan = [regex]::Matches($line, '`([\w-]+)` (\d+\.\d+\.\d+)') | ForEach-Object { "$($_.Groups[1].Value) $($_.Groups[2].Value)" }
    $ndk = Get-Content plan/dependencies.md | Where-Object { $_ -match '^\| `cargo-ndk` \| (\S+) \|' } | ForEach-Object { "cargo-ndk $($Matches[1])" }
    $plan = @($plan) + $ndk | Sort-Object
    Assert ($plan.Count -ge 5) "found only: $plan"
    foreach ($script in 'tools/enter.ps1', 'tools/enter.sh') {
        $has = [regex]::Matches((Get-Content -Raw $script), "(trunk|wasm-pack|cargo-[a-z]+)['`"]? ?[=@] ?['`"]?(\d+\.\d+\.\d+)") |
            ForEach-Object { "$($_.Groups[1].Value) $($_.Groups[2].Value)" } | Sort-Object -Unique
        Assert ("$has" -eq "$plan") "$script has: $has. The plan has: $plan"
    }
}
$cases.sh_keeps_spaces_in_the_ndk_path = {
    $bash = (Get-Command bash.exe).Source
    $facts = & ./tools/enter.ps1 -Json | ConvertFrom-Json
    $scratch = Join-Path (Split-Path -Parent $facts.main) 'au-tmp'
    $name = 'ENV-01-' + [guid]::NewGuid().ToString('N')
    $dir = Join-Path $scratch $name
    $null = New-Item -ItemType Directory -Path $dir
    try {
        # A system clang without wasm support must give way to the NDK, including in a strict shell.
        $script = @'
set -euo pipefail
export PATH="/usr/bin:$PATH"
uname() { echo Linux; }
clang() { :; }
unset CC_wasm32_unknown_unknown
here="$(dirname "$0")"
export AU_TARGET_DIR="$here/target" ANDROID_NDK_HOME="$here/Android SDK/ndk/28.1"
bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
mkdir -p "$bin"
touch "$ANDROID_NDK_HOME/source.properties"
printf '%s\n' '#!/bin/sh' 'echo "    wasm32 - WebAssembly 32-bit"' > "$bin/clang"
chmod +x "$bin/clang"
. tools/enter.sh >/dev/null
test "${CC_wasm32_unknown_unknown:-}" = "$bin/clang"
'@
        $file = Join-Path $dir 'check.sh'
        [IO.File]::WriteAllText($file, $script.Replace("`r", ""))
        & $bash $file.Replace('\', '/')
        Assert ($LASTEXITCODE -eq 0) 'LLVM was lost when the NDK path contained a space'
    } finally {
        $full = (Resolve-Path -LiteralPath $dir).Path
        if ($full -eq [IO.Path]::GetFullPath((Join-Path $scratch $name))) {
            Remove-Item -LiteralPath $full -Recurse -Force
        }
    }
}
$cases.sh_works_on_linux = {
    $bash = (Get-Command bash.exe).Source
    # Only the name of the system is faked. The script runs as it would on Linux.
    $said = & $bash -c 'uname() { echo Linux; }; . tools/enter.sh >/dev/null && . tools/enter.sh --low-memory >/dev/null && echo $CARGO_TARGET_DIR,$CARGO_BUILD_JOBS,$CARGO_INCREMENTAL'
    Assert ("$said" -match '/au-target,1,0$') "said: $said"
    $said = & $bash -c 'uname() { echo Linux; }; AU_TARGET_DIR=out-$$ JAVA_HOME=/nowhere; . tools/enter.sh 2>&1 >/dev/null; echo $CARGO_TARGET_DIR; rmdir out-$$'
    Assert ("$said" -match "JAVA_HOME is '/nowhere'.* /.+/out-\d+$") "own settings: $said"
    $said = & $bash -c 'uname() { echo Linux; }; o=out-$$; mkdir -p $o/ndk/9.1.2 $o/ndk/28.0.1 $o/ndk/99.0.0 $o/ndk/old; touch $o/ndk/9.1.2/source.properties $o/ndk/28.0.1/source.properties; AU_TARGET_DIR=$o ANDROID_HOME=$PWD/$o ANDROID_NDK_HOME=/nowhere; . tools/enter.sh 2>&1 >/dev/null; echo $ANDROID_NDK_HOME; rm -r $o'
    Assert ("$said" -match "ANDROID_NDK_HOME is '/nowhere'.* /.+/ndk/28\.0\.1$") "newest NDK: $said"
    # Every folder pretends to be on a drive of its own with 3 GB free. One does not exist yet, so the folder above it counts.
    $said = & $bash -c 'uname() { echo Linux; }; df() { echo; echo disk 1 1 3145728 1% /mnt/My ${2##*/}; }; GRADLE_USER_HOME=$PWD/plan/not/yet; . tools/enter.sh 2>&1 >/dev/null'
    Assert ("$said" -match '3 GB free on /mnt/My au-target' -and "$said" -match '3 GB free on /mnt/My plan') "full drives: $said"
    # Build scripts are often strict, and CDPATH makes cd talk.
    $said = & $bash -c 'set -euo pipefail; uname() { echo Linux; }; unset ANDROID_HOME ANDROID_SDK_ROOT ANDROID_NDK_HOME JAVA_HOME; export CDPATH=/ HOME=$PWD/plan IFS=$''\n\t''; cargo() { echo trunk v0.22.3:; echo wasm-pack v0.15.2:; echo cargo-deny v0.22.3:; echo cargo-sweep v0.8.0:; echo cargo-ndk v4.1.2:; }; . tools/enter.sh' 2>&1
    Assert (@($said).Count -eq 1 -and "$said" -match '^Aurestia builds into /.+/au-target \(\d+ GB free\)\.$') "strict shell: $said"
    $said = & $bash -c '. tools/enter.sh 2>&1 || echo code $?'
    Assert ("$said" -match 'enter\.ps1.*code 1') "on Windows it said: $said"
}

# ---- runner ------------------------------------------------------------------------------------
$helpers = @'
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
function Assert([bool]$Ok, [string]$Text) { if (!$Ok) { [Console]::Out.WriteLine($Text); exit 1 } }
'@
$shells = if ($Shell) { $Shell } else { @('powershell') + @(Get-Command pwsh -ErrorAction SilentlyContinue | Select-Object -First 1 | ForEach-Object { 'pwsh' }) }
$registry = { param($name) $user = [Environment]::GetEnvironmentVariable($name, 'User'); if ($user) { $user } else { [Environment]::GetEnvironmentVariable($name, 'Machine') } }
$git = Get-Item (Get-Command git.exe).Source
for ($gitHome = $git.Directory; $gitHome -and !(Test-Path "$($gitHome.FullName)\usr\bin\link.exe"); $gitHome = $gitHome.Parent) { }
if (!$gitHome) { throw "No usr\bin\link.exe above $($git.FullName). These tests need Git for Windows." }
$gitTools = "$($gitHome.FullName)\usr\bin"
$freshPath = @($gitTools, [Environment]::GetEnvironmentVariable('Path', 'Machine'), [Environment]::GetEnvironmentVariable('Path', 'User')) -join ';'

# rustup installs what rust-toolchain.toml asks for at the first use, and two at once break each other.
Push-Location $root; $ErrorActionPreference = 'Continue'; cargo --version 2>$null | Out-Null; $ErrorActionPreference = 'Stop'; Pop-Location

$waiting = [Collections.Queue]::new()
$Only = @($Only -split ',' | Where-Object { $_ })      # with -File, a list arrives as one text
foreach ($name in $cases.Keys) {
    if ($Only -and $name -notin $Only) { continue }
    foreach ($exe in $shells) { $waiting.Enqueue(@($name, $exe)) }
}
if (!$waiting.Count) { throw "No such case. There are: $($cases.Keys -join ', ')" }

function Start-Case($name, $exe) {
    $code = "$helpers`n`$root = '$root'`nSet-Location `$root`n$($cases[$name])"
    $info = New-Object Diagnostics.ProcessStartInfo
    $info.FileName = (Get-Command $exe).Source
    $info.Arguments = '-NoProfile -NonInteractive -OutputFormat Text -ExecutionPolicy Bypass -EncodedCommand ' + [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
    $info.UseShellExecute = $false
    $info.RedirectStandardOutput = $true
    $info.RedirectStandardError = $true
    $vars = $info.EnvironmentVariables
    foreach ($key in @($vars.Keys)) {
        if ($key -match '^(INCLUDE|LIB|LIBPATH|VC\w*|VS\w*|Windows\w*S[dD][kK]\w*|UCRTVersion|UniversalCRTSdkDir|AU_\w+|CARGO_(TARGET_DIR|INCREMENTAL|BUILD_JOBS|PROFILE_\w+)|ANDROID_\w+|JAVA_HOME|RUSTUP_TOOLCHAIN)$') { $vars.Remove($key) }
    }
    foreach ($key in 'INCLUDE', 'LIB', 'ANDROID_HOME', 'ANDROID_NDK_HOME', 'JAVA_HOME') { $value = & $registry $key; if ($value) { $vars[$key] = $value } }
    $vars['PATH'] = $freshPath
    $process = [Diagnostics.Process]::Start($info)
    [pscustomobject]@{ Name = $name; Shell = $exe; Process = $process; Out = $process.StandardOutput.ReadToEndAsync(); Err = $process.StandardError.ReadToEndAsync(); Clock = [Diagnostics.Stopwatch]::StartNew() }
}

$running = @(); $failed = 0; $total = $waiting.Count
while ($waiting.Count -or $running.Count) {
    while ($waiting.Count -and $running.Count -lt $AtOnce) { $next = $waiting.Dequeue(); $running += Start-Case $next[0] $next[1] }
    $ended = @($running | Where-Object { $_.Process.HasExited })
    foreach ($case in $ended) {
        $ok = $case.Process.ExitCode -eq 0
        '{0}  {1,-36} {2,-10} {3,5:N1} s' -f $(if ($ok) { 'ok  ' } else { 'FAIL' }), $case.Name, $case.Shell, $case.Clock.Elapsed.TotalSeconds
        if (!$ok) { $failed++; ("$($case.Out.Result)$($case.Err.Result)".Trim() -split "`r?`n" | Select-Object -First 12 | ForEach-Object { "        $_" }) }
    }
    $running = @($running | Where-Object { $_ -notin $ended })
    if (!$ended) { Start-Sleep -Milliseconds 100 }
}
"$($total - $failed) of $total passed"
exit [int]($failed -gt 0)
