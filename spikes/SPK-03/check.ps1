# The Rust integration test covers both desktop engines. Reuse these checks
# for the selected engine on Windows and in a Node worker.
function Assert-SpikeResults([string[]]$Lines, [switch]$Counters) {
    $rows = @{}
    $Lines | ConvertFrom-Csv -Delimiter "`t" | Where-Object engine -eq quickjs | ForEach-Object { $rows[$_.case] = $_ }
    $expected = [ordered]@{
        under='returned'; over='exception'; buffer='exception'; aggregate='exception'
        next='rendered'; getter='rejected'; cycle='rejected'; deep='cut'; wide='cut'; text='cut'
        eval='denied'; function='denied'; constructor='denied'; async='denied'; generator='denied'
        asyncgen='denied'; import='denied'; ambient='denied'; regex='interrupted'; jobs='interrupted'
        topEval='denied'; topAwait='returned'; topJobs='interrupted'; badModule='module-error'; staticImport='module-error'
    }
    if ($Counters) {
        $expected['topLoop'] = 'loop-cap'
        $expected['loops200000'] = $expected['frames256'] = 'returned'
        foreach ($case in 'loops200001','split','mixed','resumed') { $expected[$case] = 'loop-cap' }
        foreach ($case in 'frames257','recurse','catchStack') { $expected[$case] = 'depth-cap' }
    } else { $expected['topLoop'] = 'interrupted' }
    foreach ($case in $expected.Keys) {
        if ($rows[$case].result -ne $expected[$case]) {
            throw "Expected $case to give $($expected[$case]), got $($rows[$case].result)"
        }
    }
    foreach ($line in Get-Content -Encoding UTF8 -LiteralPath "$PSScriptRoot/cases.tsv") {
        $case = $line.Split("`t")[0]
        $row = $rows[$case]
        if ($row.ping -ne 'alive' -or [int]$row.exit -ne 0) { throw "No recovery after $case" }
    }
    foreach ($case in 'loop','recurse','catchLoop','proxy','sort','regex','jobs') {
        $row = $rows[$case]
        if ($row.result -notin 'exception','interrupted','loop-cap','depth-cap' -or
            [int]$row.us -ge 50000 -or [int]$row.wall_us -ge 50000) {
            throw "Failed to stop $case within 50 ms"
        }
    }
    foreach ($case in 'bomb','dense','string') {
        $row = $rows[$case]
        if ($row.result -notin 'exception','interrupted','loop-cap' -or [int]$row.peak_KiB -ge 65536) {
            throw "Failed to bound $case below 64 MiB"
        }
    }
    if ([int]$rows['next'].p95_us -ge 2000) { throw 'Warm render exceeded budget' }
}
