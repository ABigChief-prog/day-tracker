# Builds the Rust core to WebAssembly and stamps a new service-worker version.
# Output: the web\ folder is the complete app. Upload that folder to any HTTPS static host.
#   .\build.ps1           release build
#   .\build.ps1 -Test     run Rust unit tests first
param([switch]$Test)
# cargo writes progress to stderr; failures are detected via $LASTEXITCODE instead.
$ErrorActionPreference = 'Continue'
$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
Set-Location $PSScriptRoot

if ($Test) {
    cargo test -p day_tracker_core
    if ($LASTEXITCODE -ne 0) { throw 'Tests failed' }
}

cargo build -p day_tracker_core --release --target wasm32-unknown-unknown
if ($LASTEXITCODE -ne 0) { throw 'Rust build failed' }

wasm-bindgen target\wasm32-unknown-unknown\release\day_tracker_core.wasm --out-dir web\pkg --target web --no-typescript
if ($LASTEXITCODE -ne 0) { throw 'wasm-bindgen failed' }

if (-not (Test-Path web\icons\icon-512.png)) { node tools\make-icons.mjs }

# New cache version every build so installed phones get the update prompt.
$version = Get-Date -Format 'yyyyMMdd-HHmmss'
$sw = Get-Content web\sw.js -Raw
$sw = $sw -replace "const VERSION = '[^']*';", "const VERSION = '$version';"
[IO.File]::WriteAllText("$PSScriptRoot\web\sw.js", $sw)

$wasmKb = [math]::Round((Get-Item web\pkg\day_tracker_core_bg.wasm).Length / 1KB)
Write-Host "Built version $version (wasm $wasmKb KB). Run: node tools\serve.mjs" -ForegroundColor Green
