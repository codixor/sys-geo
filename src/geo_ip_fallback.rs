use crate::{GeoPoint, SysGeoError, detect, detect_with_timeout};
use std::{net::IpAddr, time::Duration};
use thiserror::Error;

/// Distinguishes how a returned location fix was produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoFixSource {
    System,
    GeoIp(GeoIpSource),
}

/// Identifies the `rs-geoip` runtime path used for fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoIpSource {
    PackedLz4,
    PackedPaged,
    PackedPagedMmap,
}

/// Describes how precise a returned fix should be interpreted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GeoFixAccuracy {
    Device,
    ApproximateIp,
}

/// Richer result surface for explicit system-then-IP fallback flows.
#[derive(Debug, Clone, PartialEq)]
pub struct GeoFix {
    pub point: GeoPoint,
    pub source: GeoFixSource,
    pub accuracy: GeoFixAccuracy,
    pub city_name: Option<String>,
    pub country_code: Option<String>,
}

#[cfg(feature = "country-verification")]
impl GeoFix {
    /// Check the existing fix against local geometry without changing its
    /// country, source or accuracy. No additional fallback is performed.
    /// Use `CountryPolicy::RequireAgreement` for a unique corroborated label.
    ///
    /// # Errors
    /// Returns a coordinate error if the fix is out of range.
    pub fn assess_country<'a>(
        &'a self,
        map: &'a crate::boundaries::Boundaries,
    ) -> Result<crate::boundaries::CountryEvidence<'a>, crate::boundaries::Error> {
        self.point.assess_country(map, self.country_code.as_deref())
    }
}

/// Error surface for opt-in `rs-geoip` fallback helpers.
#[derive(Debug, Error)]
pub enum GeoIpFallbackError {
    #[error(transparent)]
    System(#[from] SysGeoError),
    #[error(transparent)]
    GeoIp(#[from] rs_geoip::GeoIpError),
    #[error("system geolocation failed: {system}; rs-geoip fallback also failed: {geo_ip}")]
    Both {
        system: SysGeoError,
        geo_ip: rs_geoip::GeoIpError,
    },
}

/// Minimal trait boundary for `rs-geoip` fallback lookups.
pub trait GeoIpLookup {
    /// Resolves the supplied IP address through an approximate `rs-geoip` source.
    ///
    /// # Errors
    ///
    /// Returns the underlying `rs-geoip` error when the approximate lookup
    /// cannot be completed.
    fn lookup_ip(&self, ip: IpAddr) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError>;
}

impl GeoIpLookup for rs_geoip::GeoIpResolver {
    fn lookup_ip(&self, ip: IpAddr) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError> {
        // Keep mapped clients working with the minimum supported city reader (0.6.0).
        // Custom GeoIpLookup implementations still receive the caller's address.
        self.lookup_ip(ip.to_canonical())
    }
}

impl<T> GeoIpLookup for &T
where
    T: GeoIpLookup + ?Sized,
{
    fn lookup_ip(&self, ip: IpAddr) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError> {
        (**self).lookup_ip(ip)
    }
}

/// Applies `rs-geoip` fallback to an existing system geolocation result.
///
/// This keeps the base [`crate::detect`] API untouched while letting callers
/// opt in to approximate IP fallback explicitly.
///
/// Fallback is attempted for:
/// - `Ok(None)`
/// - [`SysGeoError::BackendUnavailable`]
/// - [`SysGeoError::InvalidCoordinates`]
///
/// Permission errors, unclassified failures, and timeouts return to the caller.
/// A deadline can expire while the host is still determining consent.
/// The packed resolver supports either address family when the pack covers it.
///
/// # Errors
///
/// Returns a typed system error, `rs-geoip` error, or both when the system path
/// fails and the fallback path also fails.
pub fn apply_geo_ip_fallback<L>(
    system_result: Result<Option<GeoPoint>, SysGeoError>,
    ip: IpAddr,
    lookup: &L,
) -> Result<Option<GeoFix>, GeoIpFallbackError>
where
    L: GeoIpLookup + ?Sized,
{
    let system_error =
        match system_result.and_then(|point| point.map(GeoPoint::validated).transpose()) {
            Ok(Some(point)) => return Ok(Some(system_fix(point))),
            Ok(None) => None,
            Err(error) if should_fallback_to_geo_ip(&error) => Some(error),
            Err(error) => return Err(GeoIpFallbackError::System(error)),
        };

    lookup
        .lookup_ip(ip)
        .and_then(|fix| fix.map(map_geo_ip_fix).transpose())
        .map_err(|geo_ip| match system_error {
            Some(system) => GeoIpFallbackError::Both { system, geo_ip },
            None => GeoIpFallbackError::GeoIp(geo_ip),
        })
}

/// Detects device geolocation first, then falls back to `rs-geoip` when the
/// system path is unavailable or returns no fix.
///
/// The caller supplies the current [`IpAddr`]; `sys-geo` does not perform its
/// own network-based public-IP discovery.
///
/// # Errors
///
/// Returns a typed system error, `rs-geoip` error, or both when the system path
/// fails and the fallback path also fails.
pub async fn detect_with_geo_ip_fallback<L>(
    ip: IpAddr,
    lookup: &L,
) -> Result<Option<GeoFix>, GeoIpFallbackError>
where
    L: GeoIpLookup + ?Sized,
{
    apply_geo_ip_fallback(detect().await, ip, lookup)
}

/// Timeout-aware variant of [`detect_with_geo_ip_fallback`].
///
/// The deadline covers system acquisition. An eligible system result can then
/// invoke the caller's synchronous [`GeoIpLookup`] outside that deadline.
/// Expiry during the system stage returns [`SysGeoError::Timeout`] directly.
///
/// # Errors
///
/// Returns a typed system error, `rs-geoip` error, or both when the system path
/// fails and the fallback path also fails.
pub async fn detect_with_timeout_and_geo_ip_fallback<L>(
    timeout: Duration,
    ip: IpAddr,
    lookup: &L,
) -> Result<Option<GeoFix>, GeoIpFallbackError>
where
    L: GeoIpLookup + ?Sized,
{
    apply_geo_ip_fallback(detect_with_timeout(timeout).await, ip, lookup)
}

fn should_fallback_to_geo_ip(error: &SysGeoError) -> bool {
    matches!(
        error,
        SysGeoError::BackendUnavailable(_) | SysGeoError::InvalidCoordinates
    )
}

fn system_fix(point: GeoPoint) -> GeoFix {
    GeoFix {
        point,
        source: GeoFixSource::System,
        accuracy: GeoFixAccuracy::Device,
        city_name: None,
        country_code: None,
    }
}

fn map_geo_ip_fix(fix: rs_geoip::GeoFix) -> Result<GeoFix, rs_geoip::GeoIpError> {
    Ok(GeoFix {
        point: GeoPoint {
            latitude: fix.point.latitude,
            longitude: fix.point.longitude,
        }
        .validated()
        .map_err(|_| rs_geoip::GeoIpError::InvalidCoordinates)?,
        source: GeoFixSource::GeoIp(map_geo_ip_source(fix.source)),
        accuracy: GeoFixAccuracy::ApproximateIp,
        city_name: fix.city_name,
        country_code: fix.country_code,
    })
}

fn map_geo_ip_source(source: rs_geoip::GeoSource) -> GeoIpSource {
    match source {
        rs_geoip::GeoSource::PackedLz4 => GeoIpSource::PackedLz4,
        rs_geoip::GeoSource::PackedPaged => GeoIpSource::PackedPaged,
        rs_geoip::GeoSource::PackedPagedMmap => GeoIpSource::PackedPagedMmap,
    }
}
