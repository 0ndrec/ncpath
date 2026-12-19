#!/bin/sh
# Builds ncpath.wasm for the demo and regenerates the pre-built example JSON.
# Needs the wasm32-wasip1 target: with rustup, rust-toolchain.toml brings it.
set -eu
cd "$(dirname "$0")/.."
cargo build --release --target wasm32-wasip1
cp target/wasm32-wasip1/release/ncpath.wasm demo/ncpath.wasm
cargo build --release
for p in demo/programs/*.nc; do
  name=$(basename "$p" .nc)
  # An example with settings of its own (a lathe) runs with them.
  settings=demo/programs/$name.settings.json
  [ -f "$settings" ] || settings=demo/settings.json
  ./target/release/ncpath -s "$settings" "$p" -o "demo/data/$name.json"
done
# The path in full: `-d demo` serves nothing when run from another directory.
echo "demo ready: serve the demo directory, for example: python3 -m http.server -d '$(pwd)/demo'"
