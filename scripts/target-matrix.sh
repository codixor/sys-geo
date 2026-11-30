#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="$ROOT/Cargo.toml"

run() {
  printf '\n==> %s\n' "$1"
  shift
  "$@"
}

installed_targets="$(rustup target list --installed)"

has_target() {
  grep -qx "$1" <<<"$installed_targets"
}

run "sys-geo host tests" \
  cargo test -p sys-geo --manifest-path "$MANIFEST"

run "sys-geo host examples" \
  cargo test -p sys-geo --examples --manifest-path "$MANIFEST"

run "sys-geo windows target" \
  cargo check -p sys-geo --target x86_64-pc-windows-msvc --tests --examples --manifest-path "$MANIFEST"

for target in \
  wasm32-unknown-unknown \
  aarch64-linux-android \
  aarch64-apple-ios \
  aarch64-apple-ios-sim \
  x86_64-apple-ios
do
  if has_target "$target"; then
    run "sys-geo target $target" \
      cargo check -p sys-geo --target "$target" --manifest-path "$MANIFEST"
  else
    printf '\n==> sys-geo target %s\n' "$target"
    printf 'skipped: target not installed\n'
  fi
done
