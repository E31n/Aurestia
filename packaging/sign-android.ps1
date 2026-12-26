# Keep signing local. This credential is protected by the current Windows account.
param([Parameter(Mandatory)][string]$Directory,
      [string]$Keys = (Join-Path $env:LOCALAPPDATA 'AurestiaPublishing'))
$ErrorActionPreference = 'Stop'
$tool = Get-ChildItem -Path "$env:ANDROID_HOME/build-tools/*/apksigner.bat" |
    Sort-Object FullName -Descending | Select-Object -First 1
if (!$tool) { throw 'Install Android SDK build-tools and set ANDROID_HOME.' }
$apk = @(Get-ChildItem -LiteralPath $Directory -Filter 'aurestia-*-android-unsigned.apk')
if ($apk.Count -ne 1) { throw 'Expected exactly one unsigned release APK' }
$signed = $apk[0].FullName -replace '-unsigned.apk$', '.apk'
if (Test-Path -LiteralPath $signed) { throw 'Signed APK already exists' }
try {
    $pass = Import-Clixml -LiteralPath (Join-Path $Keys 'password.xml')
    $env:AU_STORE_PASS = [PSCredential]::new('aurestia', $pass).GetNetworkCredential().Password
    & $tool.FullName sign --ks (Join-Path $Keys 'aurestia.p12') --ks-key-alias aurestia --ks-pass env:AU_STORE_PASS --out $signed $apk[0].FullName
    if ($LASTEXITCODE) { throw 'Signing failed' }
} finally {
    Remove-Item Env:AU_STORE_PASS -ErrorAction SilentlyContinue
}
& $tool.FullName verify --verbose --print-certs $signed
if ($LASTEXITCODE) { throw 'Verification failed' }
$env:APKSIGNER = $tool.FullName
