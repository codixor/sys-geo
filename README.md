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

## Platform permissions and timeouts

| Platform | Read permission and acquire a fix | Request permission |
| --- | --- | --- |
| Windows | Checks the location app capability before requesting a position. Access revocation returns `PermissionDenied`. Windows versions without the capability API report `Unknown` and require an explicit grant in the current process. | Call `request_permission()` from a foreground UI thread to display the Windows prompt. |
| Linux/BSD | Connects to GeoClue2 on the system D-Bus. A running service reports `Unknown` consent until the desktop agent decides. Headless sessions skip GeoClue; `SYS_GEO_SKIP_GEOCLUE=1` explicitly disables it. | The desktop agent manages consent. The helper returns `HostManagedPermission` when consent belongs to the host. |
| Android | Checks the app's current runtime grants. A missing grant reports `Unknown` because the activity may need to open Settings. Detection requires a grant. Both active and cached reads recheck the location switch and runtime grants before returning a fix or allowing fallback. Losing fine access during a read requires a fresh request. Cached fixes use monotonic age and expire after five minutes. If enabled providers return only null readings, Android can be withholding location under its app access policy. This outcome also skips IP fallback. | Request runtime permissions from the host activity when the helper returns `HostManagedPermission`. |
| macOS / iOS | Core Location delegates deliver the result on the main run loop. Keep the host event loop running while awaiting either operation. Undetermined consent yields `PermissionRequired` during detection. | Explicitly requests authorization. Configure the location usage descriptions in the app's Info.plist. |
| Browser | Uses the Permissions API where available and reports `Unknown` if the status cannot be read. Detection can display the browser's location prompt. | Starts a cancellable geolocation watch and clears it after the first result, error or cancellation. |

`detect_with_timeout` starts its budget on first poll. It covers backend setup,
permission waits and position acquisition. Zero skips provider startup. As with
other asynchronous operations, the executor and host event loop must run for the
caller to observe timeout and cancellation. An in-flight synchronous OS call
can finish before Rust regains control. Late fixes and fallback-eligible results expire when control returns. Explicit permission denials remain terminal.

The base crate remains system-first:

- no bundled IP lookup
- no reverse geocoding
- no address lookup
- no background tracking in the first pass

## Offline IP fallback

Enable `geo-ip-fallback` to try an offline city lookup after a missing device fix,
typed backend unavailability, or invalid coordinates. Provide the IP address and a
local city pack to [rs-geoip](https://crates.io/crates/rs-geoip). The fallback
helper returns the source and marks IP results as approximate. Permission denial
and unclassified platform errors return directly without consulting the IP resolver. A timeout also skips IP lookup because
permission may still be pending when the deadline expires.
The [rs-geoip 0.6.1 city pack](https://github.com/codixor/rs-geoip/releases/tag/v0.6.1)
covers both IPv4 and IPv6. The built-in resolver treats IPv4-mapped IPv6 clients as IPv4. Custom resolvers receive the original address. An address outside the supplied pack returns no fix.
Callers implementing `GeoIpLookup` should upgrade their direct rs-geoip dependency
to 0.6.1 because the trait uses its public types. The default system API needs no pack.

```sh
cargo add sys-geo --features geo-ip-fallback
```

## Optional offline country verification

Enable `country-verification` to check a point against a local
[rs-boundaries 0.4.0 pack](https://github.com/codixor/rs-boundaries/releases/tag/v0.4.0).
Verify SHA256SUMS, keep the data notice and reuse the opened map. This works
without IP fallback. Pass a device point and an optional independent country
label to `GeoPoint::assess_country`.

```rust
# #[cfg(feature = "country-verification")]
# fn check(point: sys_geo::GeoPoint) -> Result<(), sys_geo::boundaries::Error> {
use sys_geo::boundaries::{Boundaries, CountryPolicy};
let map = Boundaries::open("boundaries.bin")?;
let evidence = point.assess_country(&map, None)?;
let candidate = evidence.select(CountryPolicy::Boundary);
let verified = evidence.select(CountryPolicy::RequireAgreement);
println!("{candidate:?} {verified:?}");
# Ok(())
# }
```

With both features, call `fix.assess_country(&map)` after a successful lookup.
The result retains every matching ID and the provider code. Strict selection
requires one unambiguous two-letter country matching the label. A device
point without a label can suggest a country but cannot establish agreement.
Check the status for missing coverage, water, conflicting labels and policy
differences. A match cannot improve IP precision or establish a time zone.
Verification performs no network access, permission request or second IP lookup.

```sh
cargo run --example geo_ip_fallback --features geo-ip-fallback,country-verification -- 1.178.20.0 ip-city-packed-paged.bin --boundaries boundaries.bin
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

## CI and releases

Changes to `main` require a pull request and three passing Ubuntu jobs
(`test`, `audit` and `fuzz`). No second reviewer is required. CI uses
Rust 1.100.0 and a pinned nightly for AddressSanitizer fuzzing. Run the
platform checks below separately when changing a platform backend.

Only repository administrators can create, move or delete `v*` tags.
To release, merge the version change first and tag the merged commit with
the exact Cargo version prefixed by `v`. The release workflow checks the
live tag and main history, repeats the Linux checks, then publishes to
crates.io and GitHub. The `cratesio` environment accepts version tags only.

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
  path against a fake GeoClue service on an isolated D-Bus configured as the system bus inside Docker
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
