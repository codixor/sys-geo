#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUSTLIB_MANIFEST="${ROOT_DIR}/ios-proof/rustlib/Cargo.toml"
SWIFT_SOURCE="${ROOT_DIR}/ios-proof/SysGeoIOSManualApp.swift"
APP_NAME="SysGeoIOSManual"
BUNDLE_ID="${SYS_GEO_IOS_MANUAL_BUNDLE_ID:-com.rustmisc.sysgeo.iosmanual}"
LATITUDE="${SYS_GEO_IOS_MANUAL_LATITUDE:-37.7749}"
LONGITUDE="${SYS_GEO_IOS_MANUAL_LONGITUDE:--122.4194}"
CARGO_TARGET_DIR="${SYS_GEO_IOS_MANUAL_TARGET_DIR:-${ROOT_DIR}/target/sys-geo-ios-manual}"
MIN_IOS_VERSION="${SYS_GEO_IOS_MANUAL_MIN_VERSION:-15.0}"
BOOT_TIMEOUT_SECONDS="${SYS_GEO_IOS_MANUAL_BOOT_TIMEOUT_SECONDS:-360}"
SIMCTL_TIMEOUT_SECONDS="${SYS_GEO_IOS_MANUAL_SIMCTL_TIMEOUT_SECONDS:-60}"
SET_LOCATION="${SYS_GEO_IOS_MANUAL_SET_LOCATION:-0}"
GRANT_LOCATION="${SYS_GEO_IOS_MANUAL_GRANT_LOCATION:-0}"
SCENE_DELEGATE_CLASS="${APP_NAME}.ManualSceneDelegate"

require_tool() {
  if ! command -v "$1" >/dev/null 2>&1; then
    echo "Skipping iOS manual app; missing required tool: $1"
    exit 0
  fi
}

wait_for_simulator_boot() {
  local device_id="$1"
  local timeout_seconds="$2"

  python3 - <<'PY' "${device_id}" "${timeout_seconds}"
import json
import subprocess
import sys
import time

device_id = sys.argv[1]
timeout_seconds = int(sys.argv[2])
start = time.monotonic()

while True:
    listing = subprocess.run(
        ["xcrun", "simctl", "list", "devices", "available", "-j"],
        capture_output=True,
        text=True,
        check=True,
    )
    payload = json.loads(listing.stdout)
    devices = payload.get("devices", {})
    state = None
    name = None
    for entries in devices.values():
        for entry in entries:
            if entry.get("udid") == device_id:
                state = entry.get("state")
                name = entry.get("name")
                break
        if state is not None:
            break

    if state == "Booted":
        print(f"Simulator {name or device_id} is booted.", flush=True)
        sys.exit(0)

    if time.monotonic() - start > timeout_seconds:
        print(
            f"Timed out waiting for iOS simulator boot after {timeout_seconds}s.",
            file=sys.stderr,
        )
        sys.exit(124)

    time.sleep(1)
PY
}

run_simctl_with_timeout() {
  local timeout_seconds="$1"
  shift

  python3 - <<'PY' "${timeout_seconds}" "$@"
import subprocess
import sys

timeout_seconds = int(sys.argv[1])
command = ["xcrun", "simctl", *sys.argv[2:]]

try:
    completed = subprocess.run(command, check=False, timeout=timeout_seconds)
    sys.exit(completed.returncode)
except subprocess.TimeoutExpired:
    print(
        f"Timed out waiting for simctl command after {timeout_seconds}s: {' '.join(command)}",
        file=sys.stderr,
    )
    sys.exit(124)
PY
}

pick_rust_target() {
  local machine
  machine="$(uname -m)"
  local candidates=()

  if [[ "${machine}" == "arm64" ]]; then
    candidates=("aarch64-apple-ios-sim" "x86_64-apple-ios")
  else
    candidates=("x86_64-apple-ios" "aarch64-apple-ios-sim")
  fi

  local installed
  installed="$(rustup target list --installed)"
  local candidate
  for candidate in "${candidates[@]}"; do
    if grep -qx "${candidate}" <<<"${installed}"; then
      printf '%s\n' "${candidate}"
      return 0
    fi
  done

  return 1
}

pick_swift_target() {
  local rust_target="$1"
  local sdk_version="$2"

  case "${rust_target}" in
    x86_64-apple-ios)
      printf 'x86_64-apple-ios%s-simulator\n' "${sdk_version}"
      ;;
    aarch64-apple-ios-sim)
      printf 'arm64-apple-ios%s-simulator\n' "${sdk_version}"
      ;;
    *)
      return 1
      ;;
  esac
}

pick_simulator_device() {
  local devices_json="$1"
  python3 - <<'PY' "${devices_json}"
import json
import os
import sys

devices = json.loads(sys.argv[1]).get("devices", {})
preferred_id = os.environ.get("SYS_GEO_IOS_SIMULATOR_ID")
preferred_name = os.environ.get("SYS_GEO_IOS_SIMULATOR_NAME")

flat = []
for runtime, entries in devices.items():
    if not runtime.startswith("com.apple.CoreSimulator.SimRuntime.iOS-"):
        continue
    for entry in entries:
        if not entry.get("isAvailable", False):
            continue
        flat.append(
            {
                "udid": entry["udid"],
                "name": entry["name"],
                "state": entry.get("state", "Shutdown"),
                "runtime": runtime,
            }
        )

if preferred_id:
    for record in flat:
        if record["udid"] == preferred_id:
            print(record["udid"])
            sys.exit(0)
    sys.exit(1)

if preferred_name:
    for record in flat:
        if record["name"] == preferred_name:
            print(record["udid"])
            sys.exit(0)
    sys.exit(1)

flat.sort(key=lambda record: (record["runtime"], record["name"]))

for record in flat:
    if record["state"] == "Booted" and record["name"].startswith("iPhone"):
        print(record["udid"])
        sys.exit(0)

for record in reversed(flat):
    if record["name"].startswith("iPhone"):
        print(record["udid"])
        sys.exit(0)

if flat:
    print(flat[-1]["udid"])
    sys.exit(0)

sys.exit(1)
PY
}

if ! xcrun --find simctl >/dev/null 2>&1; then
  echo "Skipping iOS manual app; full Xcode with Simulator tools is not selected"
  exit 0
fi

require_tool python3

SDK_PATH="$(xcrun --sdk iphonesimulator --show-sdk-path 2>/dev/null || true)"
SDK_VERSION="$(xcrun --sdk iphonesimulator --show-sdk-version 2>/dev/null || true)"
if [[ -z "${SDK_PATH}" || -z "${SDK_VERSION}" ]]; then
  echo "Skipping iOS manual app; iPhoneSimulator SDK is not available"
  exit 0
fi

RUST_TARGET="$(pick_rust_target || true)"
if [[ -z "${RUST_TARGET}" ]]; then
  echo "Skipping iOS manual app; install x86_64-apple-ios or aarch64-apple-ios-sim"
  exit 0
fi

SWIFT_TARGET="$(pick_swift_target "${RUST_TARGET}" "${SDK_VERSION}")"
DEVICES_JSON="$(xcrun simctl list devices available -j)"
DEVICE_ID="$(pick_simulator_device "${DEVICES_JSON}" || true)"
if [[ -z "${DEVICE_ID}" ]]; then
  echo "Skipping iOS manual app; no available iOS simulator device found"
  exit 0
fi

DEVICE_NAME="$(python3 - <<'PY' "${DEVICES_JSON}" "${DEVICE_ID}"
import json
import sys

devices = json.loads(sys.argv[1]).get("devices", {})
target = sys.argv[2]

for entries in devices.values():
    for entry in entries:
        if entry.get("udid") == target:
            print(entry["name"])
            sys.exit(0)
sys.exit(1)
PY
)"

echo "Using iOS simulator device: ${DEVICE_NAME} (${DEVICE_ID})"
xcrun simctl boot "${DEVICE_ID}" >/dev/null 2>&1 || true
wait_for_simulator_boot "${DEVICE_ID}" "${BOOT_TIMEOUT_SECONDS}"

APP_BUILD_DIR="$(mktemp -d)"
APP_BUNDLE_DIR="${APP_BUILD_DIR}/${APP_NAME}.app"
EXECUTABLE_PATH="${APP_BUNDLE_DIR}/${APP_NAME}"
STATICLIB_PATH="${CARGO_TARGET_DIR}/${RUST_TARGET}/debug/libsys_geo_ios_proof_rustlib.a"
PLIST_PATH="${APP_BUNDLE_DIR}/Info.plist"

mkdir -p "${APP_BUNDLE_DIR}"

echo "Building Rust bridge for ${RUST_TARGET}"
CARGO_TARGET_DIR="${CARGO_TARGET_DIR}" \
  cargo build \
    --manifest-path "${RUSTLIB_MANIFEST}" \
    --target "${RUST_TARGET}"

cat >"${PLIST_PATH}" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleExecutable</key>
  <string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key>
  <string>${BUNDLE_ID}</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>${APP_NAME}</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>1.0</string>
  <key>CFBundleVersion</key>
  <string>1</string>
  <key>LSRequiresIPhoneOS</key>
  <true/>
  <key>MinimumOSVersion</key>
  <string>${MIN_IOS_VERSION}</string>
  <key>NSLocationAlwaysAndWhenInUseUsageDescription</key>
  <string>sys-geo manual iOS test needs simulator location access for validation.</string>
  <key>NSLocationAlwaysUsageDescription</key>
  <string>sys-geo manual iOS test needs simulator location access for validation.</string>
  <key>NSLocationWhenInUseUsageDescription</key>
  <string>sys-geo manual iOS test needs simulator location access for validation.</string>
  <key>UIApplicationSceneManifest</key>
  <dict>
    <key>UIApplicationSupportsMultipleScenes</key>
    <false/>
    <key>UISceneConfigurations</key>
    <dict>
      <key>UIWindowSceneSessionRoleApplication</key>
      <array>
        <dict>
          <key>UISceneConfigurationName</key>
          <string>sys-geo-manual</string>
          <key>UISceneDelegateClassName</key>
          <string>${SCENE_DELEGATE_CLASS}</string>
        </dict>
      </array>
    </dict>
  </dict>
</dict>
</plist>
EOF

echo "Compiling iOS manual app"
xcrun swiftc \
  -emit-executable \
  -module-name "${APP_NAME}" \
  -sdk "${SDK_PATH}" \
  -target "${SWIFT_TARGET}" \
  "${STATICLIB_PATH}" \
  "${SWIFT_SOURCE}" \
  -framework UIKit \
  -framework Foundation \
  -framework CoreLocation \
  -framework MapKit \
  -o "${EXECUTABLE_PATH}"

run_simctl_with_timeout "${SIMCTL_TIMEOUT_SECONDS}" install "${DEVICE_ID}" "${APP_BUNDLE_DIR}"

if [[ "${GRANT_LOCATION}" == "1" ]]; then
  run_simctl_with_timeout "${SIMCTL_TIMEOUT_SECONDS}" privacy "${DEVICE_ID}" grant location "${BUNDLE_ID}" >/dev/null 2>&1 || true
  run_simctl_with_timeout "${SIMCTL_TIMEOUT_SECONDS}" privacy "${DEVICE_ID}" grant location-always "${BUNDLE_ID}" >/dev/null 2>&1 || true
fi

if [[ "${SET_LOCATION}" == "1" ]]; then
  run_simctl_with_timeout "${SIMCTL_TIMEOUT_SECONDS}" location "${DEVICE_ID}" set "${LATITUDE},${LONGITUDE}"
fi

echo "Launching sys-geo iOS manual app"
python3 - <<'PY' "${SIMCTL_TIMEOUT_SECONDS}" "${DEVICE_ID}" "${BUNDLE_ID}"
import subprocess
import sys

timeout_seconds = int(sys.argv[1])
command = [
    "xcrun",
    "simctl",
    "launch",
    "--terminate-running-process",
    sys.argv[2],
    sys.argv[3],
]

try:
    completed = subprocess.run(command, capture_output=True, text=True, timeout=timeout_seconds)
    sys.stdout.write((completed.stdout or "") + (completed.stderr or ""))
    sys.exit(completed.returncode)
except subprocess.TimeoutExpired as error:
    if error.stdout:
        sys.stdout.write(error.stdout)
    if error.stderr:
        sys.stdout.write(error.stderr)
    print(
        f"Timed out waiting for simctl launch after {timeout_seconds}s: {' '.join(command)}",
        file=sys.stderr,
    )
    sys.exit(124)
PY

cat <<EOF

Manual app is installed and running.

Useful simulator commands:
  xcrun simctl privacy ${DEVICE_ID} grant location ${BUNDLE_ID}
  xcrun simctl privacy ${DEVICE_ID} revoke location ${BUNDLE_ID}
  xcrun simctl location ${DEVICE_ID} set ${LATITUDE},${LONGITUDE}
  xcrun simctl openurl ${DEVICE_ID} "App-Prefs:Privacy&path=LOCATION"

If you want the script to pre-grant permission and set coordinates next time:
  SYS_GEO_IOS_MANUAL_GRANT_LOCATION=1 SYS_GEO_IOS_MANUAL_SET_LOCATION=1 \\
    bash ${ROOT_DIR}/scripts/ios-simulator-manual.sh
EOF

rm -rf "${APP_BUILD_DIR}"
