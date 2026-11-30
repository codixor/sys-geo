#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

cargo test -p sys-geo --manifest-path "$ROOT/Cargo.toml"
cargo test -p sys-geo --all-features --manifest-path "$ROOT/Cargo.toml"
cargo test -p sys-geo --examples --manifest-path "$ROOT/Cargo.toml"
cargo test -p sys-geo --examples --all-features --manifest-path "$ROOT/Cargo.toml"
cargo clippy -p sys-geo --all-targets --all-features --manifest-path "$ROOT/Cargo.toml" -- -D warnings
cargo doc -p sys-geo --all-features --no-deps --manifest-path "$ROOT/Cargo.toml"
bash "$ROOT/scripts/feature-matrix.sh"
bash "$ROOT/scripts/target-matrix.sh"
echo "==> optional linux docker proof"
bash "$ROOT/scripts/proof-linux-docker.sh"
echo "==> optional wasm browser proof"
bash "$ROOT/scripts/wasm-browser-proof.sh"
echo "==> optional wasm browser Docker proof"
bash "$ROOT/scripts/wasm-browser-proof-docker.sh"
echo "==> optional android emulator proof"
bash "$ROOT/scripts/android-emulator-proof.sh"
echo "==> optional iOS simulator proof"
bash "$ROOT/scripts/ios-simulator-proof.sh"
