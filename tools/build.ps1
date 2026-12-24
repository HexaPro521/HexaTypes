# Builds the website and the Android app into dist/.
#   tools\build.ps1 web        dist\web: put these files on any static web host (https)
#   tools\build.ps1 android    dist\HexaTypes.apk (add -Test for a debuggable one)
#   tools\build.ps1 serve      shows the website at http://localhost:8080
param([ValidateSet('web', 'android', 'serve')][string]$What = 'web', [switch]$Test, [switch]$SkipWeb)
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
Set-Location $root
function Invoke-Tool { $exe, $rest = $args; & $exe @rest; if ($LASTEXITCODE) { throw "$exe failed" } }

if ($What -eq 'serve') { node tools\serve.mjs dist\web 8080; return }

if (-not $SkipWeb) {
    # Keep the paths of this computer out of the result.
    $env:RUSTFLAGS = "--remap-path-prefix=$HOME=~ --remap-path-prefix=$root=."
    Invoke-Tool cargo build --profile web --target wasm32-unknown-unknown
    New-Item -ItemType Directory -Force dist\web | Out-Null
    Copy-Item web\* dist\web -Recurse -Force
    Invoke-Tool wasm-bindgen --target web --no-typescript --out-dir dist\web\pkg target\wasm32-unknown-unknown\web\hexatypes.wasm
    '{0:n1} MB in dist\web' -f ((Get-ChildItem dist\web -Recurse -File | Measure-Object Length -Sum).Sum / 1MB)
}
if ($What -eq 'android') {
    $assets = 'dist\android-assets\web'
    if (Test-Path $assets) { Remove-Item -Recurse -Force $assets }
    New-Item -ItemType Directory -Force dist\android-assets | Out-Null
    Copy-Item dist\web $assets -Recurse
    Remove-Item "$assets\sw.js", "$assets\manifest.webmanifest"
    if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }
    $kind = if ($Test) { 'debug' } else { 'release' }
    Push-Location android
    try { Invoke-Tool .\gradlew.bat "assemble$kind" --console=plain --no-daemon -q } finally { Pop-Location }
    Copy-Item "android\app\build\outputs\apk\$kind\app-$kind.apk" dist\HexaTypes$(if ($Test) { '-debug' }).apk
    Get-Item dist\HexaTypes*.apk | ForEach-Object { '{0} {1:n1} MB' -f $_.Name, ($_.Length / 1MB) }
}
