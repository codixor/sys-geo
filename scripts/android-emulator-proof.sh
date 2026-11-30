#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="${SYS_GEO_ANDROID_TARGET:-aarch64-linux-android}"
EXAMPLE_NAME="android_geo_proof"
ADB_MODE="${SYS_GEO_ANDROID_ADB_MODE:-host}"
DOCKER_ADB_IMAGE="${SYS_GEO_ANDROID_DOCKER_ADB_IMAGE:-alpine:3.20}"
PACKAGE_NAME="${SYS_GEO_ANDROID_PACKAGE:-rust.example.android_geo_proof}"
ACTIVITY_NAME="${SYS_GEO_ANDROID_ACTIVITY:-android.app.NativeActivity}"
LATITUDE="${SYS_GEO_ANDROID_LATITUDE:-37.7749}"
LONGITUDE="${SYS_GEO_ANDROID_LONGITUDE:--122.4194}"
TEST_PROVIDER_NAME="${SYS_GEO_ANDROID_TEST_PROVIDER:-sys_geo_test}"
ADB_WRAPPER_DIR=""
TEST_PROVIDER_CONFIGURED=0
ADB_ROOTED=0

find_android_clang() {
  local target="$1"
  local generic="${target}-clang"
  if command -v "${generic}" >/dev/null 2>&1; then
    command -v "${generic}"
    return 0
  fi

  local sdk_root="${ANDROID_NDK_ROOT:-}"
  if [[ -z "${sdk_root}" ]]; then
    local android_root="${ANDROID_SDK_ROOT:-${ANDROID_HOME:-}}"
    if [[ -n "${android_root}" && -d "${android_root}/ndk" ]]; then
      sdk_root="$(find "${android_root}/ndk" -mindepth 1 -maxdepth 1 -type d | sort | tail -n 1)"
    fi
  fi

  if [[ -z "${sdk_root}" || ! -d "${sdk_root}" ]]; then
    return 1
  fi

  find "${sdk_root}/toolchains/llvm/prebuilt" \
    -path "*/bin/${target}"'*clang' \
    | sort \
    | tail -n 1
}

cleanup() {
  if [[ "${TEST_PROVIDER_CONFIGURED}" == "1" ]] && command -v adb >/dev/null 2>&1; then
    adb shell cmd location providers remove-test-provider "${TEST_PROVIDER_NAME}" >/dev/null 2>&1 || true
  fi
  if [[ "${ADB_ROOTED}" == "1" ]] && command -v adb >/dev/null 2>&1; then
    adb unroot >/dev/null 2>&1 || true
    adb wait-for-device >/dev/null 2>&1 || true
  fi
  if [[ -n "${ADB_WRAPPER_DIR}" && -d "${ADB_WRAPPER_DIR}" ]]; then
    rm -rf "${ADB_WRAPPER_DIR}"
  fi
}

trap cleanup EXIT

setup_docker_adb_wrapper() {
  if ! command -v docker >/dev/null 2>&1; then
    echo "Skipping Android proof; docker is not installed for docker adb mode"
    exit 0
  fi

  ADB_WRAPPER_DIR="$(mktemp -d)"
  cat >"${ADB_WRAPPER_DIR}/adb" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
exec docker run --rm \
  "${SYS_GEO_ANDROID_DOCKER_ADB_IMAGE:-alpine:3.20}" \
  sh -lc '
    apk add --no-cache android-tools >/dev/null 2>&1
    exec adb -H host.docker.internal -P 5037 "$@"
  ' -- "$@"
EOF
  chmod +x "${ADB_WRAPPER_DIR}/adb"
  export PATH="${ADB_WRAPPER_DIR}:${PATH}"
}

configure_mock_provider() {
  adb root >/dev/null 2>&1 || return 1
  adb wait-for-device >/dev/null 2>&1 || return 1
  ADB_ROOTED=1
  adb shell cmd location providers remove-test-provider "${TEST_PROVIDER_NAME}" >/dev/null 2>&1 || true
  adb shell cmd location providers add-test-provider "${TEST_PROVIDER_NAME}" \
    --supportsAltitude \
    --supportsSpeed \
    --supportsBearing >/dev/null 2>&1 || return 1
  adb shell cmd location providers set-test-provider-enabled "${TEST_PROVIDER_NAME}" true >/dev/null 2>&1 || return 1
  adb shell cmd location providers set-test-provider-location "${TEST_PROVIDER_NAME}" \
    --location "${LATITUDE},${LONGITUDE}" \
    --accuracy 5.0 >/dev/null 2>&1 || return 1
  TEST_PROVIDER_CONFIGURED=1
  return 0
}

if ! rustup target list --installed | grep -qx "${TARGET}"; then
  echo "Skipping Android proof; target not installed: ${TARGET}"
  exit 0
fi

CLANG="$(find_android_clang "${TARGET}")"
if [[ -z "${CLANG}" ]]; then
  echo "Skipping Android proof; Android NDK clang toolchain is not installed"
  exit 0
fi

if ! command -v cargo-apk >/dev/null 2>&1 && ! cargo apk --help >/dev/null 2>&1; then
  echo "Skipping Android proof; cargo-apk is not installed"
  exit 0
fi

if [[ "${ADB_MODE}" == "docker" ]]; then
  echo "Using Docker-backed adb client"
  setup_docker_adb_wrapper
fi

if ! command -v adb >/dev/null 2>&1; then
  echo "Skipping Android proof; adb is not installed"
  exit 0
fi

if ! adb get-state >/dev/null 2>&1; then
  echo "Skipping Android proof; no connected Android device or emulator detected"
  exit 0
fi

cd "${ROOT_DIR}"

TARGET_ENV_KEY="CC_${TARGET//-/_}"
TARGET_LINKER_KEY="CARGO_TARGET_${TARGET//-/_}_LINKER"
TARGET_LINKER_KEY="$(printf '%s' "${TARGET_LINKER_KEY}" | tr '[:lower:]' '[:upper:]')"
ANDROID_HOME_VALUE="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
APK_PATH="${ROOT_DIR}/target/debug/apk/examples/${EXAMPLE_NAME}.apk"

env -u ANDROID_SDK_ROOT \
  ANDROID_HOME="${ANDROID_HOME_VALUE}" \
  "${TARGET_ENV_KEY}=${CLANG}" \
  "${TARGET_LINKER_KEY}=${CLANG}" \
  cargo apk build \
  -p sys-geo \
  --target "${TARGET}" \
  --example "${EXAMPLE_NAME}"

adb install -r "${APK_PATH}" >/dev/null
adb shell pm grant "${PACKAGE_NAME}" android.permission.ACCESS_FINE_LOCATION >/dev/null
adb shell pm grant "${PACKAGE_NAME}" android.permission.ACCESS_COARSE_LOCATION >/dev/null
adb shell settings put secure location_mode 3 >/dev/null 2>&1 || true
adb shell cmd location set-location-enabled true >/dev/null 2>&1 || true
adb shell am force-stop "${PACKAGE_NAME}" >/dev/null 2>&1 || true
adb logcat -c >/dev/null 2>&1 || true

echo "Running sys-geo Android emulator proof"
if configure_mock_provider; then
  echo "Using rooted Android mock provider: ${TEST_PROVIDER_NAME}"
else
  echo "Rooted mock provider unavailable; falling back to emulator geo fix"
  sleep 1
  adb emu geo fix "${LONGITUDE}" "${LATITUDE}" >/dev/null
  sleep 1
  adb emu geo fix "${LONGITUDE}" "${LATITUDE}" >/dev/null
  sleep 1
fi

adb shell am start -n "${PACKAGE_NAME}/${ACTIVITY_NAME}" >/dev/null
if [[ "${TEST_PROVIDER_CONFIGURED}" != "1" ]]; then
  sleep 1
  adb emu geo fix "${LONGITUDE}" "${LATITUDE}" >/dev/null
fi

sleep 6
LOG_OUTPUT="$(adb logcat -d -s sys-geo-proof:I '*:S' || true)"
printf '%s\n' "${LOG_OUTPUT}"

if grep -q "proof-permission=Granted" <<<"${LOG_OUTPUT}" \
  && grep -q "proof-request-permission=Granted" <<<"${LOG_OUTPUT}" \
  && grep -q "proof-detect-ok latitude=${LATITUDE}" <<<"${LOG_OUTPUT}" \
  && grep -q "proof-timeout-ok latitude=" <<<"${LOG_OUTPUT}" \
  && grep -q "proof-complete" <<<"${LOG_OUTPUT}"; then
  exit 0
fi

echo "Android proof did not emit the expected granted-permission markers"
exit 1
