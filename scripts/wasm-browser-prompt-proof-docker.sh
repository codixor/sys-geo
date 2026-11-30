#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMEDRIVER_IMAGE="${CHROMEDRIVER_IMAGE:-selenium/standalone-chrome:latest}"
CHROMEDRIVER_NAME="${CHROMEDRIVER_NAME:-sys-geo-wasm-prompt-chromedriver-$$}"
CHROMEDRIVER_PORT="${CHROMEDRIVER_PORT:-4444}"
NO_VNC_PORT="${SYS_GEO_WASM_NO_VNC_PORT:-7900}"
VNC_PORT="${SYS_GEO_WASM_VNC_PORT:-5900}"
CHROMEDRIVER_URL="${CHROMEDRIVER_URL:-http://127.0.0.1:${CHROMEDRIVER_PORT}}"
WASM_TEST_PORT="${WASM_TEST_PORT:-8789}"
HOST_OS="$(uname -s)"
NO_VNC_PASSWORD="${SYS_GEO_WASM_NO_VNC_PASSWORD:-secret}"
AUTO_OPEN_NOVNC="${SYS_GEO_WASM_AUTO_OPEN_NOVNC:-0}"

run_tool() {
  if command -v rtk >/dev/null 2>&1; then
    rtk "$@"
  else
    "$@"
  fi
}

if ! command -v docker >/dev/null 2>&1; then
  echo "Skipping sys-geo wasm prompt Docker proof; docker is not installed"
  exit 0
fi

if [[ "$HOST_OS" == "Linux" ]]; then
  DOCKER_RUN_ARGS=(
    --network host
    -p "${NO_VNC_PORT}:7900"
    -p "${VNC_PORT}:5900"
  )
  STATUS_URL="${CHROMEDRIVER_URL}/status"
  CHROMEDRIVER_REMOTE="${CHROMEDRIVER_REMOTE:-$CHROMEDRIVER_URL}"
  TEST_BIND_ADDRESS="${WASM_BINDGEN_TEST_ADDRESS:-127.0.0.1:${WASM_TEST_PORT}}"
else
  DOCKER_RUN_ARGS=(
    -p "${CHROMEDRIVER_PORT}:4444"
    -p "${NO_VNC_PORT}:7900"
    -p "${VNC_PORT}:5900"
  )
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
    echo "Skipping sys-geo wasm prompt Docker proof; could not determine a host IPv4 address"
    exit 0
  fi
  TEST_BIND_ADDRESS="${WASM_BINDGEN_TEST_ADDRESS:-${HOST_IP}:${WASM_TEST_PORT}}"
fi

TEST_ORIGIN="http://${TEST_BIND_ADDRESS}"
NO_VNC_URL="http://127.0.0.1:${NO_VNC_PORT}/?autoconnect=1&resize=scale&password=${NO_VNC_PASSWORD}"

cleanup() {
  run_tool docker rm -f "$CHROMEDRIVER_NAME" >/dev/null 2>&1 || true
  [[ -n "${WEBDRIVER_JSON:-}" ]] && rm -f "$WEBDRIVER_JSON"
}
trap cleanup EXIT

if ! command -v wasm-bindgen-test-runner >/dev/null 2>&1; then
  echo "Skipping sys-geo wasm prompt Docker proof; wasm-bindgen-test-runner is not installed"
  echo "Install it with: cargo install wasm-bindgen-cli --version 0.2.118"
  exit 0
fi

WEBDRIVER_JSON="$(mktemp "${TMPDIR:-/tmp}/sys-geo-webdriver-prompt.XXXXXX.json")"
cat >"$WEBDRIVER_JSON" <<EOF
{
  "capabilities": {
    "alwaysMatch": {
      "browserName": "chrome",
      "goog:chromeOptions": {
        "args": [
          "--disable-dev-shm-usage",
          "--no-sandbox",
          "--allow-insecure-localhost",
          "--window-size=1440,960",
          "--unsafely-treat-insecure-origin-as-secure=${TEST_ORIGIN}"
        ]
      }
    }
  }
}
EOF

echo "==> compiling sys-geo manual wasm prompt proof"
cargo test \
  -p sys-geo \
  --manifest-path "$ROOT/Cargo.toml" \
  --target wasm32-unknown-unknown \
  --no-run \
  --test wasm_browser_prompt_manual

echo "==> starting interactive Chrome container: ${CHROMEDRIVER_IMAGE}"
run_tool docker run -d \
  --rm \
  --name "$CHROMEDRIVER_NAME" \
  --shm-size=2g \
  "${DOCKER_RUN_ARGS[@]}" \
  "$CHROMEDRIVER_IMAGE" >/dev/null

echo "==> waiting for remote chromedriver at ${CHROMEDRIVER_REMOTE}"
for _ in $(seq 1 60); do
  if run_tool curl -fsS "${STATUS_URL}" >/dev/null 2>&1; then
    break
  fi
  sleep 1
done

run_tool curl -fsS "${STATUS_URL}" >/dev/null

cat <<EOF
==> manual sys-geo wasm prompt proof is ready

1. Open the noVNC session:
   ${NO_VNC_URL}

2. Wait for the Chrome window to load the wasm test page.
3. When the browser geolocation prompt appears, click Allow or Block.
4. The test will finish and print the typed result back in this terminal.

This lane is the honest "did the visible prompt appear?" proof. The automated
Docker lane keeps geolocation pre-granted for deterministic CI-style coverage.
EOF

if [[ "$AUTO_OPEN_NOVNC" == "1" && "$(uname -s)" == "Darwin" ]]; then
  /usr/bin/open "${NO_VNC_URL}" >/dev/null 2>&1 || true
fi

echo "==> running sys-geo wasm prompt proof in interactive Docker Chrome"
env \
  NO_HEADLESS=1 \
  CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER="${CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUNNER:-wasm-bindgen-test-runner}" \
  WASM_BINDGEN_USE_BROWSER=1 \
  CHROMEDRIVER_REMOTE="$CHROMEDRIVER_REMOTE" \
  WASM_BINDGEN_TEST_ADDRESS="$TEST_BIND_ADDRESS" \
  WASM_BINDGEN_TEST_WEBDRIVER_JSON="$WEBDRIVER_JSON" \
  cargo test \
    -p sys-geo \
    --manifest-path "$ROOT/Cargo.toml" \
    --target wasm32-unknown-unknown \
    --test wasm_browser_prompt_manual \
    -- \
    --nocapture
