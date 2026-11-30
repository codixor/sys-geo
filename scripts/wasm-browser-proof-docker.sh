#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMEDRIVER_IMAGE="${CHROMEDRIVER_IMAGE:-selenium/standalone-chrome:latest}"
CHROMEDRIVER_NAME="${CHROMEDRIVER_NAME:-sys-geo-wasm-chromedriver-$$}"
CHROMEDRIVER_PORT="${CHROMEDRIVER_PORT:-4444}"
CHROMEDRIVER_URL="${CHROMEDRIVER_URL:-http://127.0.0.1:${CHROMEDRIVER_PORT}}"
WASM_TEST_PORT="${WASM_TEST_PORT:-8788}"
HOST_OS="$(uname -s)"

run_tool() {
  if command -v rtk >/dev/null 2>&1; then
    rtk "$@"
  else
    "$@"
  fi
}

if ! command -v docker >/dev/null 2>&1; then
  echo "Skipping sys-geo wasm Docker proof; docker is not installed"
  exit 0
fi

if [[ "$HOST_OS" == "Linux" ]]; then
  DOCKER_RUN_ARGS=(--network host)
  STATUS_URL="${CHROMEDRIVER_URL}/status"
  CHROMEDRIVER_REMOTE="${CHROMEDRIVER_REMOTE:-$CHROMEDRIVER_URL}"
  TEST_BIND_ADDRESS="${WASM_BINDGEN_TEST_ADDRESS:-127.0.0.1:${WASM_TEST_PORT}}"
else
  DOCKER_RUN_ARGS=(-p "${CHROMEDRIVER_PORT}:4444")
  STATUS_URL="${CHROMEDRIVER_URL}/status"
  CHROMEDRIVER_REMOTE="${CHROMEDRIVER_REMOTE:-$CHROMEDRIVER_URL}"
  DEFAULT_INTERFACE="$(
    route -n get default 2>/dev/null | awk '/interface:/{print $2; exit}'
  )"
  HOST_IP="$(
    if [[ -n "$DEFAULT_INTERFACE" ]]; then
      ipconfig getifaddr "$DEFAULT_INTERFACE" 2>/dev/null || true
    fi
  )"
  if [[ -z "$HOST_IP" ]]; then
    HOST_IP="$(
      ifconfig | awk '/inet / && $2 != "127.0.0.1" {print $2; exit}'
    )"
  fi
  if [[ -z "$HOST_IP" ]]; then
    echo "Skipping sys-geo wasm Docker proof; could not determine a host IPv4 address"
    exit 0
  fi
  TEST_BIND_ADDRESS="${WASM_BINDGEN_TEST_ADDRESS:-${HOST_IP}:${WASM_TEST_PORT}}"
fi

TEST_ORIGIN="http://${TEST_BIND_ADDRESS}"

cleanup() {
  run_tool docker rm -f "$CHROMEDRIVER_NAME" >/dev/null 2>&1 || true
  [[ -n "${WEBDRIVER_JSON:-}" ]] && rm -f "$WEBDRIVER_JSON"
}
trap cleanup EXIT

if ! command -v wasm-bindgen-test-runner >/dev/null 2>&1; then
  echo "Skipping sys-geo wasm Docker proof; wasm-bindgen-test-runner is not installed"
  echo "Install it with: cargo install wasm-bindgen-cli --version 0.2.118"
  exit 0
fi

WEBDRIVER_JSON="$(mktemp "${TMPDIR:-/tmp}/sys-geo-webdriver.XXXXXX.json")"
cat >"$WEBDRIVER_JSON" <<EOF
{
  "capabilities": {
    "alwaysMatch": {
      "browserName": "chrome",
      "goog:chromeOptions": {
        "args": [
          "--headless=new",
          "--disable-dev-shm-usage",
          "--no-sandbox",
          "--allow-insecure-localhost",
          "--unsafely-treat-insecure-origin-as-secure=${TEST_ORIGIN}"
        ],
        "prefs": {
          "profile.default_content_setting_values.geolocation": 1
        }
      }
    }
  }
}
EOF

echo "==> compiling sys-geo wasm browser tests"
cargo test \
  -p sys-geo \
  --manifest-path "$ROOT/Cargo.toml" \
  --target wasm32-unknown-unknown \
  --no-run \
  --test wasm_browser

echo "==> starting chromedriver container: ${CHROMEDRIVER_IMAGE}"
run_tool docker run -d \
  --rm \
  --name "$CHROMEDRIVER_NAME" \
  --shm-size=2g \
  "${DOCKER_RUN_ARGS[@]}" \
  "$CHROMEDRIVER_IMAGE" \
  bash -lc 'chromedriver --port=4444 --allowed-ips=' >/dev/null

echo "==> waiting for remote chromedriver at ${CHROMEDRIVER_REMOTE}"
for _ in $(seq 1 60); do
  if run_tool curl -fsS "${STATUS_URL}" >/dev/null 2>&1; then
    break
  fi
  sleep 1
done

run_tool curl -fsS "${STATUS_URL}" >/dev/null

echo "==> running sys-geo wasm browser tests in Docker-backed Chrome"
env \
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER:-wasm-bindgen-test-runner}" \
  WASM_BINDGEN_USE_BROWSER=1 \
  CHROMEDRIVER_REMOTE="$CHROMEDRIVER_REMOTE" \
  WASM_BINDGEN_TEST_ADDRESS="$TEST_BIND_ADDRESS" \
  WASM_BINDGEN_TEST_WEBDRIVER_JSON="$WEBDRIVER_JSON" \
  cargo test \
    -p sys-geo \
    --manifest-path "$ROOT/Cargo.toml" \
    --target wasm32-unknown-unknown \
    --test wasm_browser \
    -- \
    --nocapture
