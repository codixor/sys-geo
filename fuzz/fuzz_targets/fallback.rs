#![no_main]

use libfuzzer_sys::fuzz_target;
use rs_geoip::{
    GeoIpResolver,
    ip_city_pack::{
        PACKED_IP_CITY_DB_VERSION, PackedCityRecord, PackedIpCityDb, PackedRangeRecord,
    },
};
use std::{
    net::{IpAddr, Ipv4Addr},
    sync::OnceLock,
};
use sys_geo::{
    GeoFixAccuracy, GeoFixSource, GeoIpFallbackError, GeoPoint, SysGeoError, apply_geo_ip_fallback,
};

fn resolver() -> &'static GeoIpResolver {
    static RESOLVER: OnceLock<GeoIpResolver> = OnceLock::new();
    RESOLVER.get_or_init(|| {
        let db = PackedIpCityDb {
            version: PACKED_IP_CITY_DB_VERSION,
            city_count: 1,
            range_count: 1,
            cities: vec![PackedCityRecord {
                city_name: "Fixture".into(),
                country_code: "ZZ".into(),
                latitude: 7.0,
                longitude: -3.0,
            }],
            ranges: vec![PackedRangeRecord {
                ip_range_start: u32::from(Ipv4Addr::new(192, 0, 2, 0)),
                ip_range_end: u32::from(Ipv4Addr::new(192, 0, 2, 255)),
                city_id: 0,
            }],
        };
        GeoIpResolver::from_flat_packed_bytes(&db.encode_lz4().unwrap()).unwrap()
    })
}

fuzz_target!(|input: (u8, u8, u8)| {
    let (mode, subnet, host) = input;
    let ip = IpAddr::V4(Ipv4Addr::new(192, 0, subnet, host));
    let point = GeoPoint {
        latitude: f64::from(host) / 4.0,
        longitude: -10.0,
    };
    let system = match mode % 7 {
        0 => Ok(Some(point)),
        1 => Err(SysGeoError::PermissionDenied),
        2 => Err(SysGeoError::PermissionRequired),
        3 => Ok(None),
        4 => Err(SysGeoError::Timeout),
        5 => Err(SysGeoError::InvalidCoordinates),
        _ => Err(SysGeoError::BackendUnavailable("fixture")),
    };
    let result = apply_geo_ip_fallback(system, ip, resolver());
    match mode % 7 {
        0 => {
            let fix = result.unwrap().unwrap();
            assert_eq!(
                (fix.source, fix.accuracy, fix.point),
                (GeoFixSource::System, GeoFixAccuracy::Device, point)
            );
        }
        1 => assert!(matches!(
            result,
            Err(GeoIpFallbackError::System(SysGeoError::PermissionDenied))
        )),
        2 => assert!(matches!(
            result,
            Err(GeoIpFallbackError::System(SysGeoError::PermissionRequired))
        )),
        _ if subnet == 2 => {
            let fix = result.unwrap().unwrap();
            assert_eq!(fix.accuracy, GeoFixAccuracy::ApproximateIp);
            assert_eq!(fix.point.as_tuple(), (7.0, -3.0));
        }
        _ => assert!(result.unwrap().is_none()),
    }
});
