#![cfg(feature = "geo-ip-fallback")]

#[path = "support/city_pack.rs"]
mod city_pack;

use rs_geoip::{AccuracyKind, GeoFix as GeoIpFix, GeoIpError, GeoPoint as GeoIpPoint, GeoSource};
use std::{
    cell::{Cell, RefCell},
    net::{IpAddr, Ipv4Addr},
};
use sys_geo::{
    GeoFixAccuracy, GeoFixSource, GeoIpFallbackError, GeoIpLookup, GeoPoint, SysGeoError,
    apply_geo_ip_fallback,
};

const SAMPLE_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(1, 0, 64, 1));

#[test]
fn system_success_skips_geo_ip_lookup() {
    let lookup = PanicLookup;

    let result = apply_geo_ip_fallback(
        Ok(Some(GeoPoint {
            latitude: 37.7749,
            longitude: -122.4194,
        })),
        SAMPLE_IP,
        &lookup,
    )
    .unwrap()
    .unwrap();

    assert_eq!(result.source, GeoFixSource::System);
    assert_eq!(result.accuracy, GeoFixAccuracy::Device);
    assert_eq!(result.city_name, None);
    assert_eq!(result.country_code, None);
}

#[test]
fn missing_system_fix_falls_back_to_geo_ip() {
    let lookup = StubLookup::from_result(Ok(Some(sample_geo_ip_fix())));

    let result = apply_geo_ip_fallback(Ok(None), SAMPLE_IP, &lookup)
        .unwrap()
        .unwrap();

    assert_eq!(lookup.calls(), 1);
    assert_eq!(
        result.source,
        GeoFixSource::GeoIp(sys_geo::GeoIpSource::PackedPagedMmap)
    );
    assert_eq!(result.accuracy, GeoFixAccuracy::ApproximateIp);
    assert_eq!(result.city_name.as_deref(), Some("Hiroshima"));
    assert_eq!(result.country_code.as_deref(), Some("JP"));
}

#[test]
fn backend_unavailable_falls_back_to_geo_ip() {
    let lookup = StubLookup::from_result(Ok(Some(sample_geo_ip_fix())));

    let result = apply_geo_ip_fallback(
        Err(SysGeoError::BackendUnavailable("no system backend")),
        SAMPLE_IP,
        &lookup,
    )
    .unwrap()
    .unwrap();

    assert_eq!(lookup.calls(), 1);
    assert_eq!(
        result.source,
        GeoFixSource::GeoIp(sys_geo::GeoIpSource::PackedPagedMmap)
    );
}

#[test]
fn permission_denied_does_not_fallback() {
    let lookup = PanicLookup;

    let error =
        apply_geo_ip_fallback(Err(SysGeoError::PermissionDenied), SAMPLE_IP, &lookup).unwrap_err();

    assert!(matches!(
        error,
        GeoIpFallbackError::System(SysGeoError::PermissionDenied)
    ));
}

#[test]
fn geo_ip_failure_preserves_system_context() {
    let geo_ip_error = GeoIpError::InvalidCoordinates;
    let lookup = StubLookup::from_result(Err(geo_ip_error));

    let error = apply_geo_ip_fallback(
        Err(SysGeoError::BackendUnavailable("no system backend")),
        SAMPLE_IP,
        &lookup,
    )
    .unwrap_err();

    match error {
        GeoIpFallbackError::Both { system, geo_ip: _ } => {
            assert!(matches!(system, SysGeoError::BackendUnavailable(_)));
        }
        other => panic!("unexpected fallback error: {other:?}"),
    }
}

struct PanicLookup;

impl GeoIpLookup for PanicLookup {
    fn lookup_ip(&self, _ip: IpAddr) -> Result<Option<GeoIpFix>, GeoIpError> {
        panic!("rs-geoip lookup should not have been called");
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

#[test]
fn offline_city_pack_drives_the_published_resolver() {
    let resolver = city_pack::resolver();
    let ip = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    let fix = apply_geo_ip_fallback(Ok(None), ip, &resolver)
        .unwrap()
        .unwrap();
    assert_eq!(
        fix.source,
        GeoFixSource::GeoIp(sys_geo::GeoIpSource::PackedLz4)
    );
    assert_eq!(fix.accuracy, GeoFixAccuracy::ApproximateIp);
    assert_eq!(fix.point.as_tuple(), (42.0, -6.0));
    assert_eq!(fix.city_name.as_deref(), Some("Fixture City"));
    assert_eq!(fix.country_code.as_deref(), Some("ZZ"));
    assert!(
        apply_geo_ip_fallback(Ok(None), SAMPLE_IP, &resolver)
            .unwrap()
            .is_none()
    );
}

#[test]
fn unclassified_native_failure_never_consults_the_ip_resolver() {
    let provider = Err(SysGeoError::PlatformFailure {
        backend: "fixture",
        message: "unclassified native error".into(),
    });
    assert!(matches!(
        apply_geo_ip_fallback(provider, SAMPLE_IP, &PanicLookup),
        Err(GeoIpFallbackError::System(
            SysGeoError::PlatformFailure { .. }
        ))
    ));
}

#[test]
fn invalid_input_and_resolver_points_are_checked_at_the_public_boundary() {
    for (latitude, longitude) in [
        (f64::NAN, 0.0),
        (0.0, f64::INFINITY),
        (-91.0, 0.0),
        (0.0, 181.0),
    ] {
        let point = GeoPoint {
            latitude,
            longitude,
        };
        let mut invalid = sample_geo_ip_fix();
        invalid.point = GeoIpPoint {
            latitude,
            longitude,
        };
        let lookup = StubLookup::from_result(Ok(Some(invalid)));
        assert!(matches!(
            apply_geo_ip_fallback(Ok(Some(point)), SAMPLE_IP, &lookup),
            Err(GeoIpFallbackError::Both {
                system: SysGeoError::InvalidCoordinates,
                geo_ip: GeoIpError::InvalidCoordinates
            })
        ));
        assert_eq!(lookup.calls(), 1);
    }
}

#[test]
fn valid_coordinate_boundaries_stay_device_fixes() {
    for (latitude, longitude) in [(-90.0, -180.0), (90.0, 180.0)] {
        let point = GeoPoint {
            latitude,
            longitude,
        };
        assert_eq!(
            apply_geo_ip_fallback(Ok(Some(point)), SAMPLE_IP, &PanicLookup)
                .unwrap()
                .unwrap()
                .point,
            point
        );
    }
}
