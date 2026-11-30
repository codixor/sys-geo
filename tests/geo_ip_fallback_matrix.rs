#![cfg(feature = "geo-ip-fallback")]

#[path = "support/city_pack.rs"]
mod city_pack;

use rs_geoip::{AccuracyKind, GeoFix as GeoIpFix, GeoIpError, GeoPoint as GeoIpPoint, GeoSource};
use std::{
    cell::{Cell, RefCell},
    fmt::Write as _,
    net::{IpAddr, Ipv4Addr},
};
use sys_geo::{
    GeoFix, GeoIpFallbackError, GeoIpLookup, GeoPoint, SysGeoError, apply_geo_ip_fallback,
};

const EXPECTED: &str = include_str!("golden/geo_ip_fallback_matrix.txt");
const SAMPLE_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(1, 0, 64, 1));

#[test]
fn geo_ip_fallback_matrix_matches_golden() {
    assert_eq!(fallback_matrix(), EXPECTED);
}

fn fallback_matrix() -> String {
    let cases = [
        render_case(
            "system_success",
            Ok(Some(system_point())),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case("system_missing", Ok(None), Ok(Some(sample_geo_ip_fix()))),
        render_case(
            "backend_unavailable",
            Err(SysGeoError::BackendUnavailable("no system backend")),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "platform_failure",
            Err(SysGeoError::PlatformFailure {
                backend: "android",
                message: "provider failure".to_owned(),
            }),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "invalid_coordinates",
            Err(SysGeoError::InvalidCoordinates),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "timeout",
            Err(SysGeoError::Timeout),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "permission_denied",
            Err(SysGeoError::PermissionDenied),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "permission_required",
            Err(SysGeoError::PermissionRequired),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "host_managed",
            Err(SysGeoError::HostManagedPermission),
            Ok(Some(sample_geo_ip_fix())),
        ),
        render_case(
            "fallback_none",
            Err(SysGeoError::BackendUnavailable("no system backend")),
            Ok(None),
        ),
        render_case(
            "both_fail",
            Err(SysGeoError::BackendUnavailable("no system backend")),
            Err(GeoIpError::InvalidCoordinates),
        ),
    ];

    let mut summary = cases.join("\n\n");
    let ipv6 = "2001:db8::1".parse().unwrap();
    let outcome = apply_geo_ip_fallback(Ok(None), ipv6, &city_pack::resolver());
    write!(
        summary,
        "\n\ncase=packed_resolver_ipv6\noutcome={}\n",
        format_outcome(&outcome)
    )
    .unwrap();
    summary
}

fn render_case(
    name: &str,
    system_result: Result<Option<GeoPoint>, SysGeoError>,
    lookup_result: Result<Option<GeoIpFix>, GeoIpError>,
) -> String {
    let lookup = StubLookup::from_result(lookup_result);
    let outcome = apply_geo_ip_fallback(system_result, SAMPLE_IP, &lookup);

    format!(
        "case={name}\nlookup_calls={}\noutcome={}",
        lookup.calls(),
        format_outcome(&outcome)
    )
}

fn format_outcome(outcome: &Result<Option<GeoFix>, GeoIpFallbackError>) -> String {
    match outcome {
        Ok(Some(fix)) => format!(
            "Ok(Some(point=({:.4},{:.4}), source={:?}, accuracy={:?}, city={}, country={}))",
            fix.point.latitude,
            fix.point.longitude,
            fix.source,
            fix.accuracy,
            option_label(fix.city_name.as_deref()),
            option_label(fix.country_code.as_deref()),
        ),
        Ok(None) => "Ok(None)".to_owned(),
        Err(error) => format!("Err({})", format_error(error)),
    }
}

fn format_error(error: &GeoIpFallbackError) -> String {
    match error {
        GeoIpFallbackError::System(system) => format!("System({})", format_system_error(system)),
        GeoIpFallbackError::GeoIp(geo_ip) => format!("GeoIp({})", format_geo_ip_error(geo_ip)),
        GeoIpFallbackError::Both { system, geo_ip } => format!(
            "Both(system={}, geo_ip={})",
            format_system_error(system),
            format_geo_ip_error(geo_ip)
        ),
    }
}

fn format_system_error(error: &SysGeoError) -> String {
    match error {
        SysGeoError::BackendUnavailable(message) => format!("BackendUnavailable({message})"),
        SysGeoError::PermissionDenied => "PermissionDenied".to_owned(),
        SysGeoError::HostManagedPermission => "HostManagedPermission".to_owned(),
        SysGeoError::PermissionRequired => "PermissionRequired".to_owned(),
        SysGeoError::PlatformFailure { backend, message } => {
            format!("PlatformFailure({backend},{message})")
        }
        SysGeoError::InvalidCoordinates => "InvalidCoordinates".to_owned(),
        SysGeoError::Timeout => "Timeout".to_owned(),
    }
}

fn format_geo_ip_error(error: &GeoIpError) -> String {
    match error {
        GeoIpError::BuiltinPackUnavailable(pack) => {
            format!("BuiltinPackUnavailable({pack})")
        }
        GeoIpError::InvalidCoordinates => "InvalidCoordinates".to_owned(),
        GeoIpError::PackedIp(_) => "PackedIp(..)".to_owned(),
    }
}

fn option_label(value: Option<&str>) -> &str {
    match value {
        Some(value) => value,
        None => "None",
    }
}

fn system_point() -> GeoPoint {
    GeoPoint {
        latitude: 37.7749,
        longitude: -122.4194,
    }
}

fn sample_geo_ip_fix() -> GeoIpFix {
    GeoIpFix {
        point: GeoIpPoint {
            latitude: 34.4,
            longitude: 132.45,
        },
        source: GeoSource::PackedPagedMmap,
        accuracy_kind: AccuracyKind::ApproximateIp,
        city_name: Some("Hiroshima".to_owned()),
        country_code: Some("JP".to_owned()),
    }
}

struct StubLookup {
    calls: Cell<usize>,
    result: RefCell<Option<Result<Option<GeoIpFix>, GeoIpError>>>,
}

impl StubLookup {
    fn from_result(result: Result<Option<GeoIpFix>, GeoIpError>) -> Self {
        Self {
            calls: Cell::new(0),
            result: RefCell::new(Some(result)),
        }
    }

    fn calls(&self) -> usize {
        self.calls.get()
    }
}

impl GeoIpLookup for StubLookup {
    fn lookup_ip(&self, _ip: IpAddr) -> Result<Option<GeoIpFix>, GeoIpError> {
        self.calls.set(self.calls.get() + 1);
        self.result
            .borrow_mut()
            .take()
            .expect("stub lookup was called more than once")
    }
}
