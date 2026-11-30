#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
dockerfile="$repo_root/docker/linux-proof.Dockerfile"
image_tag="sys-geo-linux-proof:rust-1.100.0-bookworm"

docker build \
  --platform linux/amd64 \
  -t "$image_tag" \
  -f "$dockerfile" \
  "$repo_root/docker"

docker run \
  --rm \
  --platform linux/amd64 \
  -v "$repo_root:/workspace" \
  -w /workspace \
  "$image_tag" \
  bash -lc '
    export PATH="/usr/local/cargo/bin:/usr/local/rustup/toolchains/1.100.0-x86_64-unknown-linux-gnu/bin:$PATH"
    export CARGO_TARGET_DIR="/tmp/sys-geo-linux-proof-target"
    rustc --version
    cargo --version
    cargo check -p sys-geo --manifest-path Cargo.toml --tests --locked
    cargo test -p sys-geo --manifest-path Cargo.toml --test linux_docker_geoclue --locked
  '
