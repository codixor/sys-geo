use std::net::Ipv4Addr;

pub fn resolver() -> rs_geoip::GeoIpResolver {
    use rs_geoip::ip_city_pack::{
        PACKED_IP_CITY_DB_VERSION, PackedCityRecord, PackedIpCityDb, PackedRangeRecord,
    };
    let db = PackedIpCityDb {
        version: PACKED_IP_CITY_DB_VERSION,
        city_count: 1,
        range_count: 1,
        cities: vec![PackedCityRecord {
            city_name: "Fixture City".into(),
            country_code: "ZZ".into(),
            latitude: 42.0,
            longitude: -6.0,
        }],
        ranges: vec![PackedRangeRecord {
            ip_range_start: u32::from(Ipv4Addr::new(192, 0, 2, 0)),
            ip_range_end: u32::from(Ipv4Addr::new(192, 0, 2, 255)),
            city_id: 0,
        }],
    };
    rs_geoip::GeoIpResolver::from_flat_packed_bytes(&db.encode_lz4().unwrap()).unwrap()
}
