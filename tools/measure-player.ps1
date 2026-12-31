# Sample a running Windows player without interacting with its window or library.
# CPU is the percentage of total logical CPU capacity. GPU is the busiest engine
# owned by this process at each sample. Null denotes unavailable counters.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][int]$ProcessId,
    [Parameter(Mandatory)][string]$Scenario,
    [ValidateRange(3, 600)][int]$Seconds = 15
)
$ErrorActionPreference = 'Stop'
$player = Get-Process -Id $ProcessId -ErrorAction Stop
$logical = [Environment]::ProcessorCount
$timer = [Diagnostics.Stopwatch]::StartNew()
$prefix = "pid_$($ProcessId)_"
$counters = @(
    "\GPU Engine($prefix*)\Utilization Percentage"
    "\GPU Process Memory($prefix*)\Dedicated Usage"
    "\GPU Process Memory($prefix*)\Shared Usage"
)
function Get-PlayerCounterTotal($Samples, $Suffix) {
    $values = @($Samples | Where-Object { $_.Path -like "*\$Suffix" })
    if ($values.Count) {
        [math]::Round(($values | Measure-Object CookedValue -Sum).Sum / 1MB, 2)
    }
}
function Measure-PlayerInterval($Samples) {
    $player.Refresh()
    if ($player.HasExited) { throw "The player exited during $Scenario" }
    $now = $timer.Elapsed.TotalSeconds
    $used = $player.TotalProcessorTime.TotalSeconds
    if ($null -ne $last.time) {
        $engines = @($Samples | Where-Object { $_.Path -like '*\Utilization Percentage' })
        $gpu = if ($engines.Count) {
            [math]::Round(($engines | Measure-Object CookedValue -Maximum).Maximum, 2)
        }
        [pscustomobject]@{
            scenario = $Scenario
            seconds = [math]::Round($now, 2)
            cpuPercent = [math]::Round(100 * ($used - $last.cpu) / ($now - $last.time) / $logical, 3)
            workingSetMiB = [math]::Round($player.WorkingSet64 / 1MB, 2)
            privateMiB = [math]::Round($player.PrivateMemorySize64 / 1MB, 2)
            gpuPercent = $gpu
            dedicatedMiB = Get-PlayerCounterTotal $Samples 'Dedicated Usage'
            sharedMiB = Get-PlayerCounterTotal $Samples 'Shared Usage'
        }
        $last.count++
    }
    $last.time = $now
    $last.cpu = $used
}
$last = @{ time = $null; cpu = 0; count = 0 }
try {
    Get-Counter -Counter $counters -SampleInterval 1 -MaxSamples ($Seconds + 1) -ErrorAction Stop |
        ForEach-Object {
            $valid = @($_.CounterSamples | Where-Object {
                $_.InstanceName.StartsWith($prefix) -and $_.Status -in 0, 1
            })
            Measure-PlayerInterval $valid
        }
} catch {
    if ($player.HasExited) { throw }
    Write-Warning 'GPU counters unavailable. Remaining samples report CPU and memory only.'
}
if ($null -eq $last.time) { Measure-PlayerInterval @() }
while ($last.count -lt $Seconds) {
    Start-Sleep -Seconds 1
    Measure-PlayerInterval @()
}
