# sys-geo Plan

Goal: build `sys-geo` as a small, pure-Rust cross-platform system geolocation
crate with one simple async public API, explicit permission/error handling, and
a uniform latitude/longitude result across desktop, mobile, and web.

The offline IP lookup/data pipeline has been extracted to the companion
[rs-geoip](https://crates.io/crates/rs-geoip) crate. `sys-geo` stays focused on actual system geolocation.
We now also plan an explicit opt-in bridge back to `rs-geoip` for approximate
fallback when system geolocation is unavailable.

## Direction

- [x] Keep the public API intentionally small:
  - [x] `detect() -> Result<Option<GeoPoint>, SysGeoError>`
  - [x] `GeoPoint { latitude, longitude }`
- [x] Keep the base crate async because modern geolocation is async.
- [x] Use `thiserror` for public error handling.
- [x] Keep IP lookup out of the base crate.
- [x] Add an optional `rs-geoip` fallback layer without changing the base API.
- [x] Keep platform implementations pure Rust:
  - [x] Linux/BSD via D-Bus
  - [x] Windows via WinRT
  - [x] macOS via Core Location
  - [x] iOS via Core Location
  - [x] Android via JNI
  - [x] WASM via `web-sys`
- [x] Keep reverse geocoding, address lookup, and long-running tracking out of
  the first pass.

## Public API shape

- [x] Base result type:
  - [x] `GeoPoint`
  - [x] named fields `latitude` / `longitude`
- [x] Base async API:
  - [x] `detect()`
- [x] Additive helpers:
  - [x] `detect_with_timeout(...)`
  - [x] `detect_tuple()`
  - [x] `permission_status()`
- [x] Current unavailable-provider behavior is explicit:
  - [x] `Err(SysGeoError::BackendUnavailable(...))`
- [x] Optional richer fallback API:
  - [x] keep `detect()` / `detect_with_timeout(...)` unchanged
  - [x] add a separate helper for `system -> rs-geoip` fallback
  - [x] return richer source / accuracy metadata when fallback is used

## Crate choices

- [x] `thiserror` from the workspace for typed errors
- [x] `cfg-if` from the workspace for backend selection
- [x] `zbus` for Linux/BSD GeoClue2 D-Bus access
- [x] `windows` for `Windows.Devices.Geolocation`
- [x] `objc2` + `objc2-foundation` + Core Location bindings for Apple platforms
- [x] Keep the current Apple one-shot flow block-free; `block2` is available if
  a later callback shape actually needs it
- [x] `jni` + `ndk-context` for Android
- [x] `web-sys` + `wasm-bindgen-futures` for browser geolocation
- [x] Optional `rs-geoip` dependency behind a dedicated feature for fallback

## Stage 1: Clean Baseline

- [x] Extract the IP lookup/runtime work into `rs-geoip`
- [x] Keep `sys-geo` as a clean crate again
- [x] Keep root tests under `tests/`
- [x] Keep examples focused on the system API only
- [x] Keep validation scripts small and honest

## Stage 2: Core API And Error Model

- [x] Add `GeoPoint`
- [x] Add `SysGeoError` with `thiserror`
- [x] Add stable error variants for:
  - [x] permission denied
  - [x] permission required / prompt needed
  - [x] backend unavailable
  - [x] timeout
  - [x] provider returned invalid coordinates
  - [x] platform call failed
- [x] Keep the top-level API framework-neutral:
  - [x] no Tokio requirement
  - [x] no Dioxus requirement
  - [x] no callback-only public API

## Stage 3: Linux/BSD Backend

- [x] Implement GeoClue2 access over `zbus`
- [x] Model the GeoClue manager/client/session flow cleanly
- [x] Keep desktop ID and authorization requirements explicit
- [x] Separate:
  - [x] D-Bus connection failure
  - [x] service unavailable
  - [x] permission denied
  - [x] no current fix
- [x] skip GeoClue probing quickly on headless/server/WSL-style sessions that
      do not expose a real desktop geolocation environment

## Stage 4: Windows Backend

- [x] Implement `Geolocator` through the `windows` crate
- [x] Keep the WinRT async boundary narrow
- [x] Model permission denial separately from platform failure
- [x] Use the native timeout-aware one-shot overload for `detect_with_timeout(...)`
- [x] Add Windows-target response mapping tests

## Stage 5: Apple Backends

- [x] Add a shared Core Location backend layer
- [x] macOS:
  - [x] request one-shot location safely
  - [x] document bundle/runtime caveats
- [x] iOS:
  - [x] keep main-thread rules explicit
  - [x] document required usage-description keys
- [x] Audit every `unsafe` block with focused SAFETY comments

## Stage 6: Android Backend

- [x] Implement a first-pass native Android backend through `jni` + `ndk-context`
- [x] Keep runtime permission failures typed
- [x] Avoid Java helper glue in the first pass if possible
- [x] Use `LocationManager` provider access from pure Rust JNI calls
- [x] Return the newest enabled provider `getLastKnownLocation(...)` fix
- [x] Add a timeout-aware active one-shot path with `getCurrentLocation(...)`
- [x] Keep cached provider lookup as the fallback when the active callback path
  cannot be constructed on the runtime

## Stage 7: WASM Backend

- [x] Implement browser detection with `web-sys`
- [x] Separate:
  - [x] no window
  - [x] insecure context
  - [x] permission denied
  - [x] API unsupported
  - [x] timeout / no fix

## Stage 8: Test Matrix And Proof

- [x] Root tests in `tests/`
- [x] Base examples:
  - [x] `detect`
  - [x] `detect_with_timeout`
- [x] Validation script
- [x] Target matrix script for:
  - [x] iOS
  - [x] Android
  - [x] wasm
  - [x] Windows
- [x] Final green matrix once the first backend lands:
  - [x] `cargo test`
  - [x] `cargo clippy --all-targets -D warnings`
  - [x] `cargo doc --no-deps`

Retained proof surface:

- public API and capability contract in `tests/capability_matrix.rs`
- cross-target validation in `scripts/validate.sh`, `scripts/feature-matrix.sh`,
  and `scripts/target-matrix.sh`
- real Linux Docker GeoClue proof in `tests/linux_docker_geoclue.rs` and
  `scripts/proof-linux-docker.sh`
- real wasm browser proof in `scripts/wasm-browser-proof.sh`
- Docker-backed wasm browser proof in `scripts/wasm-browser-proof-docker.sh`
- interactive Docker/noVNC wasm prompt proof in
  `scripts/wasm-browser-prompt-proof-docker.sh`
- real Android emulator/device proof in `scripts/android-emulator-proof.sh`
- real iOS simulator proof in `ios-proof/` and
  `scripts/ios-simulator-proof.sh`

Current proof reality:

- Windows / iOS / Android / wasm entries in the target matrix are compile coverage
- host `cargo test` gives real runtime proof only for the current host backend
- Linux now has a real Docker proof for the GeoClue D-Bus backend path using a fake
  GeoClue service on an isolated system bus; a full desktop GeoClue provider session is still
  a stronger environment-specific check, but Linux is no longer compile-only
- wasm browser and Android emulator now have dedicated runtime proof scripts instead of
  being implied by target compilation
- wasm `request_permission()` now drives a real browser geolocation request instead
  of delegating to `permission_status()`, and the browser tests retain that contract
  directly so prompt-first flows do not regress silently
- the interactive Docker/noVNC wasm lane is now the honest "did the visible
  browser prompt appear?" proof; the headless Docker lane remains the
  deterministic CI-style path with pre-granted geolocation
- iOS now has a dedicated simulator proof lane instead of only compile coverage, and the
  current simulator output proves the granted-success path end to end, including
  successful `detect()` and `detect_with_timeout(...)` coordinates on the simulator
- the Android emulator proof now grants location permission and prefers a rooted
  mock-location provider for deterministic coordinates before launch
- when rooted mock-location is unavailable, the script still falls back to `adb emu geo fix`,
  but the retained green proof path is the rooted mock provider because it shows up in the
  Android location stack as a real last-known fix
- current Android emulator output proves the granted-success path end to end, including
  successful `detect()` and `detect_with_timeout(...)` coordinates on the emulator

## Stage 9: Optional `rs-geoip` Fallback

- [x] Keep the system-first API intact:
  - [x] no silent fallback inside `detect()`
  - [x] no bundled public-IP HTTP lookup in `sys-geo`
- [x] Add an additive fallback feature:
  - [x] `geo-ip-fallback`
  - [x] optional dependency on [rs-geoip](https://crates.io/crates/rs-geoip)
- [x] Add a richer result surface for fallback-aware calls:
  - [x] `GeoFix`
  - [x] `GeoFixSource`
  - [x] `GeoFixAccuracy`
- [x] Add a dedicated helper instead of changing `detect()`:
  - [x] caller supplies the current `IpAddr`
  - [x] caller supplies or opens a `rs_geoip::GeoIpResolver`
  - [x] helper first tries system geolocation
  - [x] helper falls back to `rs-geoip` only when the system path returns
        `Ok(None)` or a typed unavailability/error state
- [x] Keep fallback classification explicit:
  - [x] system fix is marked as precise device geolocation
  - [x] `rs-geoip` fix is marked as approximate IP geolocation
  - [x] optional city / country metadata only appears for `rs-geoip` results
- [x] Add proof coverage:
  - [x] system success does not touch `rs-geoip`
  - [x] `Ok(None)` falls back cleanly
  - [x] `BackendUnavailable` falls back cleanly
  - [x] typed `rs-geoip` failure is surfaced honestly

Retained fallback proof now lives in:

- `tests/geo_ip_fallback.rs` for targeted unit coverage
- `tests/geo_ip_fallback_matrix.rs` for the explicit fallback/capability matrix
