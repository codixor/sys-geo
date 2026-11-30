use std::{fmt::Write as _, future::Future, time::Duration};

use sys_geo::{
    GeoPoint, PermissionStatus, SysGeoError, detect, detect_tuple, detect_with_timeout,
    permission_status, request_permission,
};

#[cfg(feature = "geo-ip-fallback")]
use std::net::IpAddr;
#[cfg(feature = "geo-ip-fallback")]
use sys_geo::{
    GeoFix, GeoFixAccuracy, GeoFixSource, GeoIpFallbackError, GeoIpLookup, GeoIpSource,
    apply_geo_ip_fallback, detect_with_geo_ip_fallback, detect_with_timeout_and_geo_ip_fallback,
};

#[cfg(not(feature = "geo-ip-fallback"))]
const EXPECTED: &str = include_str!("golden/capability_matrix_base.txt");

#[cfg(feature = "geo-ip-fallback")]
const EXPECTED: &str = include_str!("golden/capability_matrix_geo_ip_fallback.txt");

#[test]
fn capability_matrix_matches_golden() {
    assert_detect_signature(detect);
    assert_detect_with_timeout_signature(detect_with_timeout);
    assert_detect_tuple_signature(detect_tuple);
    assert_permission_status_signature(permission_status);
    assert_request_permission_signature(request_permission);

    #[cfg(feature = "geo-ip-fallback")]
    {
        assert_apply_geo_ip_fallback_signature(apply_geo_ip_fallback::<NoopLookup>);
        assert_detect_with_geo_ip_fallback_signature();
        assert_detect_with_timeout_and_geo_ip_fallback_signature();
    }

    assert_eq!(capability_summary(), EXPECTED);
}

fn capability_summary() -> String {
    let point = GeoPoint {
        latitude: 12.5,
        longitude: -45.25,
    };
    let permission_variants = [
        PermissionStatus::Granted,
        PermissionStatus::Denied,
        PermissionStatus::Prompt,
        PermissionStatus::Unknown,
        PermissionStatus::Unsupported,
    ];

    let mut summary = String::new();
    summary.push_str("base.detect=Result<Option<GeoPoint>, SysGeoError>\n");
    summary.push_str("base.detect_with_timeout=Result<Option<GeoPoint>, SysGeoError>\n");
    summary.push_str("base.detect_tuple=Result<Option<(f64, f64)>, SysGeoError>\n");
    summary.push_str("base.permission_status=Result<PermissionStatus, SysGeoError>\n");
    summary.push_str("base.request_permission=Result<PermissionStatus, SysGeoError>\n");
    let _ = writeln!(summary, "geo_point.as_tuple={:?}", point.as_tuple());
    summary.push_str("permission_status.variants=");
    summary.push_str(&join_debug(&permission_variants));
    summary.push('\n');

    #[cfg(feature = "geo-ip-fallback")]
    {
        let sources = [
            GeoFixSource::System,
            GeoFixSource::GeoIp(GeoIpSource::PackedLz4),
            GeoFixSource::GeoIp(GeoIpSource::PackedPaged),
            GeoFixSource::GeoIp(GeoIpSource::PackedPagedMmap),
        ];
        let accuracies = [GeoFixAccuracy::Device, GeoFixAccuracy::ApproximateIp];

        summary.push_str("feature.geo_ip_fallback=true\n");
        summary.push_str(
            "fallback.helpers=apply_geo_ip_fallback|detect_with_geo_ip_fallback|detect_with_timeout_and_geo_ip_fallback\n",
        );
        summary.push_str("fallback.sources=");
        summary.push_str(&join_debug(&sources));
        summary.push('\n');
        summary.push_str("fallback.accuracy=");
        summary.push_str(&join_debug(&accuracies));
        summary.push('\n');
    }

    #[cfg(not(feature = "geo-ip-fallback"))]
    {
        summary.push_str("feature.geo_ip_fallback=false\n");
    }

    summary
}

fn join_debug<T>(values: &[T]) -> String
where
    T: std::fmt::Debug,
{
    let mut joined = String::new();
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            joined.push('|');
        }
        let _ = write!(joined, "{value:?}");
    }
    joined
}

fn assert_detect_signature<Fut>(_: fn() -> Fut)
where
    Fut: Future<Output = Result<Option<GeoPoint>, SysGeoError>>,
{
}

fn assert_detect_with_timeout_signature<Fut>(_: fn(Duration) -> Fut)
where
    Fut: Future<Output = Result<Option<GeoPoint>, SysGeoError>>,
{
}

fn assert_detect_tuple_signature<Fut>(_: fn() -> Fut)
where
    Fut: Future<Output = Result<Option<(f64, f64)>, SysGeoError>>,
{
}

fn assert_permission_status_signature<Fut>(_: fn() -> Fut)
where
    Fut: Future<Output = Result<PermissionStatus, SysGeoError>>,
{
}

fn assert_request_permission_signature<Fut>(_: fn() -> Fut)
where
    Fut: Future<Output = Result<PermissionStatus, SysGeoError>>,
{
}

#[cfg(feature = "geo-ip-fallback")]
type ApplyGeoIpFallbackFn = fn(
    Result<Option<GeoPoint>, SysGeoError>,
    IpAddr,
    &NoopLookup,
) -> Result<Option<GeoFix>, GeoIpFallbackError>;

#[cfg(feature = "geo-ip-fallback")]
fn assert_apply_geo_ip_fallback_signature(_: ApplyGeoIpFallbackFn) {}

#[cfg(feature = "geo-ip-fallback")]
fn assert_detect_with_geo_ip_fallback_signature() {
    let lookup = NoopLookup;
    let future = detect_with_geo_ip_fallback(IpAddr::from([127, 0, 0, 1]), &lookup);
    assert_geo_ip_future(&future);
}

#[cfg(feature = "geo-ip-fallback")]
fn assert_detect_with_timeout_and_geo_ip_fallback_signature() {
    let lookup = NoopLookup;
    let future = detect_with_timeout_and_geo_ip_fallback(
        Duration::from_millis(5),
        IpAddr::from([127, 0, 0, 1]),
        &lookup,
    );
    assert_geo_ip_future(&future);
}

#[cfg(feature = "geo-ip-fallback")]
fn assert_geo_ip_future<Fut>(_: &Fut)
where
    Fut: Future<Output = Result<Option<GeoFix>, GeoIpFallbackError>>,
{
}

#[cfg(feature = "geo-ip-fallback")]
struct NoopLookup;

#[cfg(feature = "geo-ip-fallback")]
impl GeoIpLookup for NoopLookup {
    fn lookup_ip(&self, _ip: IpAddr) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError> {
        Ok(None)
    }
}
