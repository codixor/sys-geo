use std::time::Duration;

use sys_geo::{
    GeoPoint, PermissionStatus, SysGeoError, detect, detect_tuple, detect_with_timeout,
    permission_status, request_permission,
};

#[test]
fn detect_returns_a_typed_result() {
    let result = pollster::block_on(detect());
    assert_detect_result(result);
}

#[test]
fn detect_tuple_returns_a_typed_result() {
    let result = pollster::block_on(detect_tuple());
    match result {
        Ok(Some((latitude, longitude))) => assert_valid_point(GeoPoint {
            latitude,
            longitude,
        }),
        Ok(None) => {}
        Err(err) => assert_typed_error(&err),
    }
}

#[test]
fn detect_with_timeout_returns_a_typed_result() {
    let result = pollster::block_on(detect_with_timeout(Duration::from_millis(5)));
    assert_detect_result(result);
}

#[test]
fn permission_status_returns_a_typed_result() {
    let result = pollster::block_on(permission_status());
    match result {
        Ok(
            PermissionStatus::Granted
            | PermissionStatus::Denied
            | PermissionStatus::Prompt
            | PermissionStatus::Unknown
            | PermissionStatus::Unsupported,
        )
        | Err(
            SysGeoError::BackendUnavailable(_)
            | SysGeoError::PermissionDenied
            | SysGeoError::PlatformFailure { .. },
        ) => {}
        Err(other) => panic!("unexpected permission status error: {other:?}"),
    }
}

#[test]
fn request_permission_returns_a_typed_result() {
    let result = pollster::block_on(request_permission());
    match result {
        Ok(
            PermissionStatus::Granted
            | PermissionStatus::Denied
            | PermissionStatus::Prompt
            | PermissionStatus::Unknown
            | PermissionStatus::Unsupported,
        )
        | Err(
            SysGeoError::BackendUnavailable(_)
            | SysGeoError::HostManagedPermission
            | SysGeoError::PermissionDenied
            | SysGeoError::PlatformFailure { .. },
        ) => {}
        Err(other) => panic!("unexpected request_permission error: {other:?}"),
    }
}

fn assert_detect_result(result: Result<Option<GeoPoint>, SysGeoError>) {
    match result {
        Ok(Some(point)) => assert_valid_point(point),
        Ok(None) => {}
        Err(err) => assert_typed_error(&err),
    }
}

fn assert_valid_point(point: GeoPoint) {
    assert!((-90.0..=90.0).contains(&point.latitude));
    assert!((-180.0..=180.0).contains(&point.longitude));
}

fn assert_typed_error(error: &SysGeoError) {
    match error {
        SysGeoError::BackendUnavailable(_)
        | SysGeoError::PermissionDenied
        | SysGeoError::PermissionRequired
        | SysGeoError::HostManagedPermission
        | SysGeoError::InvalidCoordinates
        | SysGeoError::Timeout
        | SysGeoError::PlatformFailure { .. } => {}
    }
}
