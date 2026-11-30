#![no_main]

use libfuzzer_sys::fuzz_target;
use rs_geoip::{
    GeoIpResolver,
    ip_city_pack::{
        PACKED_IP_CITY_DB_VERSION, PackedCityRecord, PackedIpCityDb, PackedRangeRecord,
    },
};
use std::{
    cell::Cell,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::OnceLock,
};
use sys_geo::{
    GeoFixAccuracy, GeoFixSource, GeoIpFallbackError, GeoIpLookup, GeoPoint, SysGeoError,
    apply_geo_ip_fallback,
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

struct CountingResolver(Cell<u8>);

impl GeoIpLookup for CountingResolver {
    fn lookup_ip(&self, ip: IpAddr) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError> {
        self.0.set(self.0.get() + 1);
        resolver().lookup_ip(ip)
    }
}

fuzz_target!(|input: (u8, u8, u8)| {
    let (mode, subnet, host) = input;
    let ip = if mode & 0x80 == 0 {
        IpAddr::V4(Ipv4Addr::new(192, 0, subnet, host))
    } else {
        IpAddr::V6(Ipv6Addr::LOCALHOST)
    };
    let point = GeoPoint {
        latitude: f64::from(host) / 4.0,
        longitude: -10.0,
    };
    let system = match mode % 10 {
        0 => Ok(Some(point)),
        1 => Err(SysGeoError::PermissionDenied),
        2 => Err(SysGeoError::PermissionRequired),
        3 => Ok(None),
        4 => Err(SysGeoError::Timeout),
        5 => Err(SysGeoError::InvalidCoordinates),
        9 => Ok(Some(GeoPoint {
            latitude: f64::NAN,
            longitude: 0.0,
        })),
        7 => Err(SysGeoError::PlatformFailure {
            backend: "fixture",
            message: "unclassified".into(),
        }),
        8 => Err(SysGeoError::HostManagedPermission),
        _ => Err(SysGeoError::BackendUnavailable("fixture")),
    };
    let lookup = CountingResolver(Cell::new(0));
    let result = apply_geo_ip_fallback(system, ip, &lookup);
    assert_eq!(lookup.0.get(), u8::from(matches!(mode % 10, 3 | 5 | 6 | 9)));
    match mode % 10 {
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
        4 => assert!(matches!(
            result,
            Err(GeoIpFallbackError::System(SysGeoError::Timeout))
        )),
        7 => assert!(matches!(
            result,
            Err(GeoIpFallbackError::System(
                SysGeoError::PlatformFailure { .. }
            ))
        )),
        8 => assert!(matches!(
            result,
            Err(GeoIpFallbackError::System(
                SysGeoError::HostManagedPermission
            ))
        )),
        _ if ip.is_ipv4() && subnet == 2 => {
            let fix = result.unwrap().unwrap();
            assert_eq!(fix.accuracy, GeoFixAccuracy::ApproximateIp);
            assert_eq!(fix.point.as_tuple(), (7.0, -3.0));
        }
        _ => assert!(result.unwrap().is_none()),
    }
});
