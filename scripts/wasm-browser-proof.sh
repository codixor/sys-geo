#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BROWSER="${SYS_GEO_WASM_BROWSER:-chrome}"
RUN_BROWSER="${SYS_GEO_WASM_RUN_BROWSER:-1}"
HEADLESS="${SYS_GEO_WASM_HEADLESS:-1}"

case "$BROWSER" in
  chrome|firefox|safari)
    ;;
  *)
    echo "Unsupported browser '$BROWSER'. Use chrome, firefox, or safari." >&2
    exit 1
    ;;
esac

BROWSER_ENV=("WASM_BINDGEN_USE_BROWSER=1")

case "$BROWSER" in
  chrome)
    if [[ -n "${CHROMEDRIVER:-}" ]]; then
      BROWSER_ENV+=("CHROMEDRIVER=$CHROMEDRIVER")
    elif command -v chromedriver >/dev/null 2>&1; then
      BROWSER_ENV+=("CHROMEDRIVER=$(command -v chromedriver)")
    fi

    if [[ -n "${GOOGLE_CHROME_BIN:-}" ]]; then
      BROWSER_ENV+=("GOOGLE_CHROME_BIN=$GOOGLE_CHROME_BIN")
    elif [[ -x "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome" ]]; then
      BROWSER_ENV+=("GOOGLE_CHROME_BIN=/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
    elif [[ -x "/Applications/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing" ]]; then
      BROWSER_ENV+=("GOOGLE_CHROME_BIN=/Applications/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing")
    fi
    ;;
  firefox)
    BROWSER_ENV+=("GECKODRIVER=${GECKODRIVER:-geckodriver}")
    ;;
  safari)
    BROWSER_ENV+=("SAFARIDRIVER=${SAFARIDRIVER:-/System/Cryptexes/App/usr/bin/safaridriver}")
    ;;
esac

if [[ "$HEADLESS" == "0" ]]; then
  BROWSER_ENV+=("NO_HEADLESS=1")
fi

echo "==> compiling sys-geo wasm browser tests"
cargo test \
  -p sys-geo \
  --manifest-path "$ROOT/Cargo.toml" \
  --target wasm32-unknown-unknown \
  --no-run \
  --test wasm_browser

if [[ "$RUN_BROWSER" != "1" ]]; then
  echo "==> compile-only validation completed"
  echo "==> set SYS_GEO_WASM_RUN_BROWSER=1 to attempt a real browser run"
  exit 0
fi

if ! command -v wasm-bindgen-test-runner >/dev/null 2>&1; then
  echo "skipped: wasm-bindgen-test-runner is not installed"
  exit 0
fi

echo "==> running sys-geo wasm browser tests with ${BROWSER}"
env \
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER:-wasm-bindgen-test-runner}" \
  "${BROWSER_ENV[@]}" \
  cargo test \
    -p sys-geo \
    --manifest-path "$ROOT/Cargo.toml" \
    --target wasm32-unknown-unknown \
    --test wasm_browser \
    -- \
    --nocapture
