# Builds ncpath.wasm for the demo and regenerates the pre-built example JSON.
# Needs the wasm32-wasip1 target: rustup target add wasm32-wasip1
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
cargo build --release --target wasm32-wasip1
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Copy-Item target/wasm32-wasip1/release/ncpath.wasm demo/ncpath.wasm
cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
foreach ($p in Get-ChildItem demo/programs/*.nc) {
    & ./target/release/ncpath.exe -s demo/settings.json $p.FullName -o "demo/data/$($p.BaseName).json"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
Write-Host 'demo ready: serve the demo directory, for example: python -m http.server -d demo'
