#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

run() {
  printf '\n==> %s\n' "$1"
  shift
  "$@"
}

run "sys-geo default" \
  cargo check -p sys-geo --manifest-path "$ROOT/Cargo.toml"

run "sys-geo no-default-features" \
  cargo check -p sys-geo --manifest-path "$ROOT/Cargo.toml" --no-default-features

run "sys-geo geo-ip-fallback" \
  cargo check -p sys-geo --manifest-path "$ROOT/Cargo.toml" --features geo-ip-fallback

run "sys-geo all-features" \
  cargo check -p sys-geo --manifest-path "$ROOT/Cargo.toml" --all-features
