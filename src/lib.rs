#![forbid(unsafe_op_in_unsafe_fn)]

//! Pure-Rust cross-platform system geolocation.
//!
//! The long-term base API stays intentionally small:
//!
//! - [`detect`] for system geolocation
//! - [`GeoPoint`] for uniform latitude/longitude output
//! - [`request_permission`] for explicit prompt-driven permission flows

/// Offline country evidence, selection policies and the reusable pack reader.
#[cfg(feature = "country-verification")]
pub use rs_boundaries as boundaries;

mod deadline;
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
    #[cfg(any(
        feature = "geo-ip-fallback",
        feature = "country-verification",
        target_arch = "wasm32",
        target_os = "windows",
        target_os = "linux",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
        target_os = "macos",
        target_os = "ios",
        target_os = "android"
    ))]
    fn validated(self) -> Result<Self, SysGeoError> {
        if (-90.0..=90.0).contains(&self.latitude) && (-180.0..=180.0).contains(&self.longitude) {
            Ok(self)
        } else {
            Err(SysGeoError::InvalidCoordinates)
        }
    }

    /// Compare this point with a local country pack and an optional provider label.
    ///
    /// Pass `None` for a device fix without an independent label. In that case
    /// `CountryPolicy::Boundary` can suggest a country, while strict agreement
    /// remains unavailable. This method never requests permission or looks up an IP.
    ///
    /// # Errors
    /// Returns a coordinate error outside the valid latitude and longitude ranges.
    #[cfg(feature = "country-verification")]
    pub fn assess_country<'a>(
        self,
        map: &'a boundaries::Boundaries,
        provider: Option<&'a str>,
    ) -> Result<boundaries::CountryEvidence<'a>, boundaries::Error> {
        let point = self
            .validated()
            .map_err(|_| boundaries::Error::Coordinate)?;
        map.assess(point.latitude, point.longitude, provider)
    }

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
    /// The host cannot determine consent without user or platform interaction.
    Unknown,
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
/// The timeout starts on the first poll and covers provider setup, authorization
/// and position acquisition. A zero timeout returns before starting the provider.
/// The executor must keep polling and the host event loop running. A synchronous
/// OS call already in progress can return control only when that call completes.
///
/// # Errors
///
/// Returns the same typed error path as [`detect`].
pub async fn detect_with_timeout(timeout: Duration) -> Result<Option<GeoPoint>, SysGeoError> {
    deadline::within(timeout, platform::detect(Some(timeout))).await
}

/// Reports the current best-effort permission state for system geolocation.
///
/// Returns [`PermissionStatus::Unknown`] when the backend cannot observe consent.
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
/// cannot initiate or resolve the permission request. Android activities and
/// `GeoClue` desktop agents manage their own prompts and can return
/// [`SysGeoError::HostManagedPermission`]. Windows requests require a foreground UI thread.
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
