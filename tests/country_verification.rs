#![cfg(feature = "country-verification")]
#![forbid(unsafe_code)]

use sys_geo::{
    GeoPoint,
    boundaries::{Boundaries, CountryPolicy as Policy, CountryStatus as Status},
};

// Synthetic rectangles, independent of political geography. Rebuild with
// boundaries import-geojson tests/fixtures/countries.geojson countries.cbx 60 code
fn map() -> Boundaries {
    Boundaries::from_bytes(include_bytes!("fixtures/countries.cbx")).unwrap()
}
fn point(latitude: f64, longitude: f64) -> GeoPoint {
    GeoPoint {
        latitude,
        longitude,
    }
}

#[test]
fn device_points_can_suggest_but_cannot_confirm_an_independent_country() {
    let m = map();
    let e = point(25., 55.).assess_country(&m, None).unwrap();
    assert_eq!(e.status, Status::NoProvider);
    assert_eq!(e.select(Policy::Boundary), Some("AE"));
    assert_eq!(e.select(Policy::RequireAgreement), None);
    assert!(e.ids.contains(&"AE-DU"));
    for p in [point(91., 0.), point(0., 361.), point(f64::NAN, 0.)] {
        assert!(p.assess_country(&m, None).is_err());
    }
}

#[test]
fn strict_selection_handles_overlap_water_missing_coverage_policy_and_subdivisions() {
    let m = map();
    for (p, cc, status, strict) in [
        (point(25., 55.), "AE", Status::Agreement, Some("AE")),
        (point(25., 55.), "US", Status::Conflict, None),
        (point(25., 55.), "ZZ", Status::OutsideCoverage, None),
        (point(0., 0.), "AE", Status::NoLandMatch, None),
        (point(32., 35.), "PS", Status::PolicyReview, None),
        (point(48., 2.), "FR", Status::Agreement, None),
        (point(10., 5.), "AE", Status::Conflict, None),
    ] {
        let e = p.assess_country(&m, Some(cc)).unwrap();
        assert_eq!(e.status, status);
        assert_eq!(e.select(Policy::Provider), Some(cc));
        assert_eq!(e.select(Policy::RequireAgreement), strict);
    }
    assert_eq!(
        point(10., 5.)
            .assess_country(&m, None)
            .unwrap()
            .select(Policy::Boundary),
        None
    );
}

#[cfg(feature = "geo-ip-fallback")]
#[test]
fn real_dual_stack_resolver_preserves_conflicting_labels_and_system_precedence() {
    use rs_geoip::{
        GeoIpResolver,
        ip_city_pack::{
            CityTimeZones, Ipv6CityRange, PACKED_IP_CITY_DB_VERSION, PackedCityRecord,
            PackedIpCityDb, PackedRangeRecord, PagedPackedIpCityDb,
        },
    };
    use sys_geo::{GeoFixAccuracy, GeoFixSource, SysGeoError, apply_geo_ip_fallback};
    let m = map();
    let db = PackedIpCityDb {
        version: PACKED_IP_CITY_DB_VERSION,
        city_count: 1,
        range_count: 1,
        cities: vec![PackedCityRecord {
            city_name: "Fixture".into(),
            country_code: "US".into(),
            latitude: 25.,
            longitude: 55.,
        }],
        ranges: vec![PackedRangeRecord {
            ip_range_start: 1,
            ip_range_end: 4,
            city_id: 0,
        }],
    };
    let v6 = "2001:db8::1".parse().unwrap();
    let zones = CityTimeZones::from_city_names([Some("Asia/Dubai")]).unwrap();
    let bytes = PagedPackedIpCityDb::from_flat(&db, 1)
        .unwrap()
        .encode_bytes_with_ipv6(&zones, &[Ipv6CityRange::new(v6, v6, 0)])
        .unwrap();
    let resolver = GeoIpResolver::from_paged_packed_bytes(&bytes).unwrap();
    for ip in [
        "0.0.0.1".parse().unwrap(),
        "::ffff:0.0.0.1".parse().unwrap(),
        v6.into(),
    ] {
        let fix = apply_geo_ip_fallback(Ok(None), ip, &resolver)
            .unwrap()
            .unwrap();
        let e = fix.assess_country(&m).unwrap();
        assert_eq!(e.status, Status::Conflict);
        assert_eq!(e.select(Policy::RequireAgreement), None);
        assert_eq!(e.select(Policy::Boundary), Some("AE"));
        assert_eq!(fix.accuracy, GeoFixAccuracy::ApproximateIp);
        assert_eq!(fix.country_code.as_deref(), Some("US"));
        assert_eq!(fix.city_name.as_deref(), Some("Fixture"));
        let device = apply_geo_ip_fallback(Ok(Some(point(25., 55.))), ip, &resolver)
            .unwrap()
            .unwrap();
        assert_eq!(device.source, GeoFixSource::System);
        assert_eq!(
            device.assess_country(&m).unwrap().status,
            Status::NoProvider
        );
        assert!(apply_geo_ip_fallback(Err(SysGeoError::PermissionDenied), ip, &resolver).is_err());
    }
}
