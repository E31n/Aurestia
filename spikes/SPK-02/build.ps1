# Builds dist/ and gives up by itself when the PC runs out of memory, because other work goes on here.
param([string]$Tools, [double]$KeepFreeGB = 1.0)
Set-Location $PSScriptRoot
& ../../tools/enter.ps1 3>$null | Out-Null
if (!$Tools) {
    $common = git rev-parse --path-format=absolute --git-common-dir
    $Tools = Join-Path (Split-Path -Parent $common) '.tri/.local/tools/web'
}
if (Test-Path -LiteralPath $Tools) {
    $env:PATH = "$Tools\trunk;$Tools\bindgen;$Tools\binaryen\bin;$env:PATH"
}
$env:CARGO_BUILD_JOBS = '2'; $env:NO_COLOR = 'true'
$clock = [Diagnostics.Stopwatch]::StartNew()
$run = Start-Process trunk -ArgumentList 'build', '--release', '--offline' -NoNewWindow -PassThru -RedirectStandardError build.log -RedirectStandardOutput build.out
$null = $run.Handle
$least = 99; $most = 0
while (!$run.HasExited) {
    Start-Sleep 3
    $free = (Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory / 1MB
    $big = (Get-Process rustc, wasm-opt -ErrorAction SilentlyContinue | Measure-Object PrivateMemorySize64 -Maximum).Maximum / 1GB
    $least = [math]::Min($least, $free); $most = [math]::Max($most, $big)
    if ($free -lt $KeepFreeGB) {
        $all = Get-CimInstance Win32_Process
        $mine = @($run.Id)
        do { $before = $mine.Count; $mine += $all | Where-Object { $mine -contains $_.ParentProcessId -and $mine -notcontains $_.ProcessId } | ForEach-Object ProcessId } while ($mine.Count -gt $before)
        $mine | ForEach-Object { Stop-Process -Id $_ -Force -Confirm:$false -ErrorAction SilentlyContinue }
        "stopped: only $([math]::Round($free, 1)) GB were left"; break
    }
}
$run.WaitForExit()
Get-Content build.log | Where-Object { $_ -notmatch 'Compiling|^\s*$' } | Select-Object -Last 12
"exit $($run.ExitCode) after $([int]$clock.Elapsed.TotalSeconds) s, least free $([math]::Round($least, 1)) GB, largest process $([math]::Round($most, 1)) GB"
Get-ChildItem dist -ErrorAction SilentlyContinue | ForEach-Object { '{0,-24} {1,8:n2} MB' -f $_.Name, ($_.Length / 1MB) }
exit $run.ExitCode
