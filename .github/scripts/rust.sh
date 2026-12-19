#!/bin/sh
# Installs the Rust toolchain pinned in rust-toolchain.toml, adds the targets
# given as arguments, and fails unless rustc is that version. Every workflow
# builds with it, so the pin is the one place the version is written.
set -eu
want=$(sed -n 's/^channel = "\(.*\)"/\1/p' rust-toolchain.toml)
if ! command -v rustup >/dev/null 2>&1; then
  curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none
  PATH="$HOME/.cargo/bin:$PATH"
  if [ -n "${GITHUB_PATH:-}" ]; then echo "$HOME/.cargo/bin" >> "$GITHUB_PATH"; fi
fi
# With no argument, rustup installs the toolchain of the file with its
# components and targets; an older rustup needs the name.
rustup toolchain install || rustup toolchain install "$want"
for target in "$@"; do rustup target add "$target"; done
got=$(rustc --version | cut -d' ' -f2)
if [ "$got" != "$want" ]; then
  echo "::error::rustc is $got, rust-toolchain.toml pins $want"
  exit 1
fi
echo "rustc $got"
