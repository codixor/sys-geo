use super::{
    AppCapabilityAccessStatus as Access, E_ACCESSDENIED, ERROR_ACCESS_DISABLED_BY_POLICY,
    ERROR_PRIVILEGE_NOT_HELD, ERROR_TIMEOUT, Error, GeoPoint, IAsyncOperation, PermissionStatus,
    SysGeoError, duration_to_timespan, map_permission_status, map_windows_error, require_grant,
    wait_for_operation,
};
use std::time::Duration;

#[test]
fn capability_status_uses_consent_and_preserves_unknown() {
    for (native, expected) in [
        (Access::Allowed, PermissionStatus::Granted),
        (Access::DeniedByUser, PermissionStatus::Denied),
        (Access::DeniedBySystem, PermissionStatus::Denied),
        (Access::NotDeclaredByApp, PermissionStatus::Denied),
        (Access::UserPromptRequired, PermissionStatus::Prompt),
        (Access(99), PermissionStatus::Unknown),
    ] {
        assert_eq!(map_permission_status(native), expected);
    }
}

#[test]
fn detection_requires_a_current_or_legacy_explicit_grant() {
    assert!(matches!(
        require_grant(None, false),
        Err(SysGeoError::PermissionRequired)
    ));
    assert!(require_grant(None, true).is_ok());
    assert!(require_grant(Some(PermissionStatus::Granted), false).is_ok());
    for status in [PermissionStatus::Prompt, PermissionStatus::Unknown] {
        assert!(matches!(
            require_grant(Some(status), true),
            Err(SysGeoError::PermissionRequired)
        ));
    }
    assert!(matches!(
        require_grant(Some(PermissionStatus::Denied), true),
        Err(SysGeoError::PermissionDenied)
    ));
}

#[test]
fn winrt_position_failure_after_grant_preserves_denial() {
    require_grant(Some(PermissionStatus::Granted), false).unwrap();
    let denied = IAsyncOperation::<i32>::ready(Err(Error::from_hresult(E_ACCESSDENIED)));
    let result = pollster::block_on(wait_for_operation(denied));
    assert!(matches!(result, Err(SysGeoError::PermissionDenied)));

    #[cfg(feature = "geo-ip-fallback")]
    {
        struct UnexpectedLookup;
        impl crate::GeoIpLookup for UnexpectedLookup {
            fn lookup_ip(
                &self,
                _: std::net::IpAddr,
            ) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError> {
                panic!("a revoked permission reached the IP resolver")
            }
        }
        assert!(matches!(
            crate::apply_geo_ip_fallback(
                result.map(|_| None),
                [192, 0, 2, 1].into(),
                &UnexpectedLookup
            ),
            Err(crate::GeoIpFallbackError::System(
                SysGeoError::PermissionDenied
            ))
        ));
    }
}

#[test]
fn maps_policy_and_timeout_hresult() {
    for error in [ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_PRIVILEGE_NOT_HELD] {
        assert!(matches!(
            map_windows_error(error.into()),
            SysGeoError::PermissionDenied
        ));
    }
    assert!(matches!(
        map_windows_error(ERROR_TIMEOUT.into()),
        SysGeoError::Timeout
    ));
}

#[test]
fn duration_conversion_uses_100ns_ticks() {
    assert_eq!(
        duration_to_timespan(Duration::from_millis(1)).duration,
        10_000
    );
    assert_eq!(duration_to_timespan(Duration::MAX).duration, i64::MAX);
}

#[test]
fn checked_point_rejects_invalid_coordinates() {
    for (latitude, longitude) in [(f64::NAN, 10.0), (100.0, 10.0)] {
        assert!(matches!(
            GeoPoint {
                latitude,
                longitude
            }
            .validated(),
            Err(SysGeoError::InvalidCoordinates)
        ));
    }
}
