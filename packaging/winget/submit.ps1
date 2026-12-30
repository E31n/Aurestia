# WinGetCreate reads WINGET_CREATE_GITHUB_TOKEN from the environment.
$ErrorActionPreference = 'Stop'
if (!$env:WINGET_CREATE_GITHUB_TOKEN) { throw 'Set the WINGET_TOKEN Actions secret.' }
if ($env:RELEASE_TAG -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') { throw 'Invalid tag' }
$version = $env:RELEASE_TAG.Substring(1)
$folder = (Resolve-Path -LiteralPath "distribution/E31n.Aurestia/$version").Path

# Avoid submitting the same version again when only the other registry needs a retry.
$repo = 'microsoft/winget-pkgs'
$headers = @{ 'User-Agent' = 'Aurestia-distribution' }
$existing = Invoke-WebRequest -SkipHttpErrorCheck -Headers $headers -Uri "https://api.github.com/repos/$repo/contents/manifests/e/E31n/Aurestia/$version"
if ($existing.StatusCode -eq 200) { Write-Output "WinGet already has $version."; return }
if ($existing.StatusCode -ne 404) { throw "Package lookup failed with HTTP $($existing.StatusCode)" }
$query = [uri]::EscapeDataString("repo:$repo is:pr is:open in:title `"E31n.Aurestia`" `"$version`"")
$prs = Invoke-RestMethod -Headers $headers -Uri "https://api.github.com/search/issues?q=$query"
if ($prs.incomplete_results) { throw 'Incomplete GitHub search. Retry later.' }
$match = $prs.items | Where-Object {
    $_.title -match "(?:^|\s)E31n\.Aurestia\s+(?:version\s+)?v?$([regex]::Escape($version))\s*$"
}
if ($match) { Write-Output "Existing WinGet submission $($match.html_url)"; return }

$exe = Join-Path $env:RUNNER_TEMP 'wingetcreate.exe'
$uri = 'https://github.com/microsoft/winget-create/releases/download/v1.28.1.0/wingetcreate.exe'
Invoke-WebRequest -Uri $uri -OutFile $exe
$expected = '63d980ba79e97042395bd6eb5992c2db9e01e9e7a8a22958a95c288f27310413'
if ((Get-FileHash -Algorithm SHA256 -LiteralPath $exe).Hash -ne $expected) { throw 'Unexpected WinGetCreate SHA-256' }
& $exe submit --no-open --prtitle "E31n.Aurestia version $version" $folder
if ($LASTEXITCODE -ne 0) { throw 'WinGet submission failed.' }
