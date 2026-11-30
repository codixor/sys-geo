#![forbid(unsafe_op_in_unsafe_fn)]

//! Pure-Rust cross-platform system geolocation.
//!
//! The long-term base API stays intentionally small:
//!
//! - [`detect`] for system geolocation
//! - [`GeoPoint`] for uniform latitude/longitude output
//! - [`request_permission`] for explicit prompt-driven permission flows

mod error;
#[cfg(feature = "geo-ip-fallback")]
mod geo_ip_fallback;
mod platform;
#[doc(hidden)]
pub mod test_support;

use std::time::Duration;

pub use error::SysGeoError;
#[cfg(feature = "geo-ip-fallback")]
pub use geo_ip_fallback::{
    GeoFix, GeoFixAccuracy, GeoFixSource, GeoIpFallbackError, GeoIpLookup, GeoIpSource,
    apply_geo_ip_fallback, detect_with_geo_ip_fallback, detect_with_timeout_and_geo_ip_fallback,
};

/// Uniform geolocation point returned by `sys-geo`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoPoint {
    pub latitude: f64,
    pub longitude: f64,
}

impl GeoPoint {
    /// Returns this point as a tuple.
    #[must_use]
    pub fn as_tuple(self) -> (f64, f64) {
        (self.latitude, self.longitude)
    }
}

/// Best-effort system geolocation permission state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionStatus {
    Granted,
    Denied,
    Prompt,
    Unsupported,
}

/// Detects the current device location.
///
/// # Errors
///
/// Returns a typed provider error when the active platform backend is
/// unavailable, denied, or fails to produce a valid one-shot fix.
pub async fn detect() -> Result<Option<GeoPoint>, SysGeoError> {
    platform::detect(None).await
}

/// Detects the current device location with a timeout.
///
/// This is an additive helper over [`detect`]. Backends that expose a native
/// timeout-aware one-shot API can use it directly; other backends may still
/// delegate to the same detection flow for now.
///
/// # Errors
///
/// Returns the same typed error path as [`detect`].
pub async fn detect_with_timeout(timeout: Duration) -> Result<Option<GeoPoint>, SysGeoError> {
    platform::detect(Some(timeout)).await
}

/// Reports the current best-effort permission state for system geolocation.
///
/// This is additive and may use platform-specific heuristics until every target
/// has a dedicated permission API.
///
/// # Errors
///
/// Returns a typed provider error when the active platform implementation
/// cannot query geolocation availability or permission state.
pub async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    platform::permission_status().await
}

/// Explicitly requests geolocation permission where the active host supports it.
///
/// This keeps permission prompts user-triggered for hosts that require an
/// explicit authorization step before a location fix can be acquired.
///
/// # Errors
///
/// Returns a typed provider error when the active platform implementation
/// cannot initiate or resolve the permission request.
pub async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    platform::request_permission().await
}

/// Convenience wrapper returning the current point as a tuple.
///
/// # Errors
///
/// Returns the same typed error path as [`detect`].
pub async fn detect_tuple() -> Result<Option<(f64, f64)>, SysGeoError> {
    Ok(detect().await?.map(GeoPoint::as_tuple))
}
