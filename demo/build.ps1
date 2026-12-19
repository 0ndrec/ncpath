# Builds ncpath.wasm for the demo and regenerates the pre-built example JSON.
# Needs the wasm32-wasip1 target: with rustup, rust-toolchain.toml brings it.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
cargo build --release --target wasm32-wasip1
if ($LASTEXITCODE) { exit $LASTEXITCODE }
Copy-Item target/wasm32-wasip1/release/ncpath.wasm demo/ncpath.wasm
cargo build --release
if ($LASTEXITCODE) { exit $LASTEXITCODE }
foreach ($p in Get-ChildItem demo/programs/*.nc) {
    # An example with settings of its own (a lathe) runs with them.
    $settings = "demo/programs/$($p.BaseName).settings.json"
    if (-not (Test-Path $settings)) { $settings = 'demo/settings.json' }
    & ./target/release/ncpath.exe -s $settings $p.FullName -o "demo/data/$($p.BaseName).json"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
}
# The path in full: `-d demo` serves nothing when run from another directory.
Write-Host "demo ready: serve the demo directory, for example: python -m http.server -d `"$(Resolve-Path demo)`""
