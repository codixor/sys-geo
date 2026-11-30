# sys-geo

Use the operating system or browser to obtain a latitude and longitude in Rust.
Install with `cargo add sys-geo` on Rust 1.100 or later.

## Current API

```rust
pub struct GeoPoint {
    pub latitude: f64,
    pub longitude: f64,
}

pub async fn detect() -> Result<Option<GeoPoint>, SysGeoError>;
pub async fn detect_with_timeout(
    timeout: std::time::Duration,
) -> Result<Option<GeoPoint>, SysGeoError>;
pub async fn detect_tuple() -> Result<Option<(f64, f64)>, SysGeoError>;
pub async fn permission_status() -> Result<PermissionStatus, SysGeoError>;
pub async fn request_permission() -> Result<PermissionStatus, SysGeoError>;
```

Today, platform dispatch is real across the main target families:

- Windows has the first actual native backend through WinRT `Geolocator`
- Linux/BSD has a real GeoClue2 backend over D-Bus
- macOS and iOS now share a real Core Location backend
- Android now has a real JNI backend over `LocationManager`
- the retained Android proof lane is host-backed by a Makepad Android activity
  via `sys-android-env`, so the activity/JNI seam stays part of the proof
  surface instead of being hidden behind the library boundary
- Browser/wasm has a real `web-sys` geolocation backend

## Direction

Current backend shape:

- Linux/BSD via GeoClue2 and `zbus` (implemented)
- Linux/BSD now fast-paths to backend-unavailable behavior on
  headless/server/WSL-style sessions that do not look like a real desktop
  geolocation environment, instead of forcing slow session-bus attempts
- set `SYS_GEO_SKIP_GEOCLUE=1` to force that fast-path explicitly on
  server-style deployments
- Windows via WinRT and `windows` (implemented)
- macOS and iOS via Core Location (implemented)
- Android via `jni` and `ndk-context` (implemented)
- WASM via `web-sys` (implemented)

Current additive helper status:

- `permission_status()` exists now
- `request_permission()` exists now for explicit prompt-first flows
- Windows has a best-effort status mapping through `Geolocator::LocationStatus()`
- Linux/BSD maps GeoClue availability to a best-effort `Prompt` or
  `Unsupported` state
- Apple maps Core Location authorization status directly, exposes an explicit
  `request_permission()` prompt path, and requires both prompt and one-shot
  detection calls to run on the main thread
- wasm maps browser Permissions API states where available and now drives a
  real `navigator.geolocation.getCurrentPosition(...)` call from
  `request_permission()` so browser prompt-first flows do not silently degrade
  to a status-only query
- Android maps manifest/runtime permission availability directly and returns
  `PermissionRequired` when location access has not been granted

Android-specific notes:

- the first Android backend is intentionally pure Rust and avoids Java helper
  glue
- `detect()` keeps the lightweight cached path and returns the newest enabled
  provider's `getLastKnownLocation(...)` result
- `detect_with_timeout(...)` now attempts a real
  `LocationManager.getCurrentLocation(...)` one-shot request on API 30+
- if the runtime cannot build the reflective callback bridge for that active
  path, Android falls back to the cached provider result instead of failing the
  whole call

Apple-specific notes:

- `detect()` / `detect_with_timeout(...)` must run on the main thread on Apple
  targets because Core Location delegate delivery is run-loop driven
- `request_permission()` now drives `requestWhenInUseAuthorization()` and
  returns the updated typed permission state when the host responds
- first-run command-line usage may return `PermissionRequired` until the user
  grants location access
- bundled Apple apps still need the usual location usage-description keys in
  their Info.plist

The base crate remains system-first:

- no bundled IP lookup
- no reverse geocoding
- no address lookup
- no background tracking in the first pass

## Offline IP fallback

Enable `geo-ip-fallback` to try an offline city lookup after a missing device fix,
backend failure, timeout, or invalid coordinates. Provide the IP address and a
local city pack to [rs-geoip](https://crates.io/crates/rs-geoip). The fallback
helper returns the source and marks IP results as approximate. Permission denial
and requests for permission are returned directly. No dataset or IP-discovery
service is required for the default system API.

```sh
cargo add sys-geo --features geo-ip-fallback
```

## Examples

- [detect.rs](./examples/detect.rs)
- [detect_with_timeout.rs](./examples/detect_with_timeout.rs)
- [permission_status.rs](./examples/permission_status.rs)
- [geo_ip_fallback.rs](./examples/geo_ip_fallback.rs)
  (`--features geo-ip-fallback`)

Run the fallback example with an IP address and a local paged city pack:

```sh
cargo run --example geo_ip_fallback --features geo-ip-fallback -- 192.0.2.1 /path/to/ip-city-packed-paged.bin
```

## Validation

Run `cargo deny --locked --all-features check` to check the dependency graph.
The `fallback` fuzz target uses a synthetic offline city database to exercise
permission handling, system fixes, IP matches, and misses. Run it on Linux with
`cargo +nightly fuzz run fallback`.

- [validate.sh](./scripts/validate.sh)
- [feature-matrix.sh](./scripts/feature-matrix.sh)
- [target-matrix.sh](./scripts/target-matrix.sh)
- [proof-linux-docker.sh](./scripts/proof-linux-docker.sh)
- [wasm-browser-proof.sh](./scripts/wasm-browser-proof.sh)
- [wasm-browser-proof-docker.sh](./scripts/wasm-browser-proof-docker.sh)
- [wasm-browser-prompt-proof-docker.sh](./scripts/wasm-browser-prompt-proof-docker.sh)
- [android-emulator-proof.sh](./scripts/android-emulator-proof.sh)
- [ios-simulator-proof.sh](./scripts/ios-simulator-proof.sh)
- retained API/capability proof in [tests/capability_matrix.rs](./tests/capability_matrix.rs)
- retained fallback proof in [tests/geo_ip_fallback_matrix.rs](./tests/geo_ip_fallback_matrix.rs)

`feature-matrix.sh` now checks the crate's feature surface:

- default
- `--no-default-features`
- `--features geo-ip-fallback`
- `--all-features`

`target-matrix.sh` now checks the cross-target surface:

- host tests/examples
- Windows target checks
- installed wasm / Android / iOS target checks

Runtime proof today is intentionally separated from compile coverage:

- [proof-linux-docker.sh](./scripts/proof-linux-docker.sh) runs the real Linux/BSD backend
  path against a fake GeoClue service on a real session D-Bus inside Docker
- [wasm-browser-proof.sh](./scripts/wasm-browser-proof.sh) runs the real browser lane when
  `wasm-bindgen-test-runner` and a supported browser are available
- [wasm-browser-proof-docker.sh](./scripts/wasm-browser-proof-docker.sh) runs the
  same wasm browser lane against a Docker-backed Chrome WebDriver session and now
  proves that `request_permission()` actually invokes the browser geolocation API
- [wasm-browser-prompt-proof-docker.sh](./scripts/wasm-browser-prompt-proof-docker.sh)
  is the interactive Docker/noVNC lane for literal prompt visibility: it keeps
  geolocation in the browser's default prompt state, opens Chrome in a live
  container session, and waits for a human Allow/Block click before the wasm
  test resolves
- [android-emulator-proof.sh](./scripts/android-emulator-proof.sh) runs the real Android
  emulator/device lane when `cargo-apk`, the Android NDK, and `adb` are available
  and now pre-grants location permission plus prefers a rooted mock-location provider
  for deterministic coordinates before launch
- [ios-simulator-proof.sh](./scripts/ios-simulator-proof.sh) now runs the real iOS
  simulator proof lane by building a tiny UIKit app plus a Rust `staticlib` bridge,
  then using `simctl` to install it, grant location permission, set a simulator
  location, launch it, and assert the proof markers from the simulator log stream
- on emulator/device setups where `adbd root` is unavailable, the script falls back to
  `adb emu geo fix`, but the strongest retained proof path is still the rooted mock
  provider because it produces a real last-known fix visible to Android's location stack
- the Android proof now exercises the real granted-success path end to end and asserts:
  - `proof-permission=Granted`
  - `proof-request-permission=Granted`
  - `proof-detect-ok latitude=... longitude=...`
  - `proof-timeout-ok latitude=... longitude=...`
- the iOS simulator proof now exercises the real granted-success path end to end and
  asserts:
  - `proof-permission=Granted`
  - `proof-request-permission=Granted`
  - `proof-detect-ok latitude=... longitude=...`
  - `proof-timeout-ok latitude=... longitude=...`
  - `proof-complete`
- the Linux Docker lane is not a full desktop provider test, but it does exercise the
  actual GeoClue D-Bus client path through the public API instead of only compile coverage

The current fallback proof surface is intentionally visible:

- [tests/geo_ip_fallback.rs](./tests/geo_ip_fallback.rs) keeps targeted unit cases
- [tests/geo_ip_fallback_matrix.rs](./tests/geo_ip_fallback_matrix.rs) snapshots the
  explicit fallback contract across system success, `Ok(None)`, typed unavailability,
  permission errors, and combined failure paths
