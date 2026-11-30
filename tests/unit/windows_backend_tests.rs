use super::{
    GeolocationAccessStatus, PermissionStatus, PositionStatus, SysGeoError, TimeSpan,
    checked_point, duration_to_timespan, map_access_status, map_permission_status,
};
use std::time::Duration;

#[test]
fn access_status_mapping_is_typed() {
    assert!(map_access_status(GeolocationAccessStatus::Allowed).is_ok());
    assert!(matches!(
        map_access_status(GeolocationAccessStatus::Denied),
        Err(SysGeoError::PermissionDenied)
    ));
    assert!(matches!(
        map_access_status(GeolocationAccessStatus::Unspecified),
        Err(SysGeoError::PermissionRequired)
    ));
}

#[test]
fn position_status_mapping_is_typed() {
    assert_eq!(
        map_permission_status(PositionStatus::Disabled).unwrap(),
        PermissionStatus::Denied
    );
    assert_eq!(
        map_permission_status(PositionStatus::NotInitialized).unwrap(),
        PermissionStatus::Prompt
    );
    assert_eq!(
        map_permission_status(PositionStatus::NotAvailable).unwrap(),
        PermissionStatus::Unsupported
    );
    assert_eq!(
        map_permission_status(PositionStatus::Ready).unwrap(),
        PermissionStatus::Granted
    );
    assert_eq!(
        map_permission_status(PositionStatus::Initializing).unwrap(),
        PermissionStatus::Granted
    );
    assert_eq!(
        map_permission_status(PositionStatus::NoData).unwrap(),
        PermissionStatus::Granted
    );
}

#[test]
fn duration_conversion_uses_100ns_ticks() {
    assert_eq!(
        duration_to_timespan(Duration::from_millis(1)).duration,
        TimeSpan { duration: 10_000 }.duration
    );
}

#[test]
fn checked_point_rejects_invalid_coordinates() {
    assert!(checked_point(37.7749, -122.4194).unwrap().is_some());
    assert!(matches!(
        checked_point(f64::NAN, 10.0),
        Err(SysGeoError::InvalidCoordinates)
    ));
    assert!(matches!(
        checked_point(100.0, 10.0),
        Err(SysGeoError::InvalidCoordinates)
    ));
}
