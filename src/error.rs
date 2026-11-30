use thiserror::Error;

/// Typed errors exposed by `sys-geo`.
#[derive(Debug, Error)]
pub enum SysGeoError {
    #[error("sys-geo backend is not available: {0}")]
    BackendUnavailable(&'static str),
    #[error("location permission was denied")]
    PermissionDenied,
    #[error("location permission is required before a fix can be acquired")]
    PermissionRequired,
    #[error("the host app or desktop agent must manage the location permission request")]
    HostManagedPermission,
    #[error("{backend} geolocation provider failed: {message}")]
    PlatformFailure {
        backend: &'static str,
        message: String,
    },
    #[error("provider returned invalid coordinates")]
    InvalidCoordinates,
    #[error("timed out while waiting for a geolocation fix")]
    Timeout,
}

impl SysGeoError {
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn platform_failure(backend: &'static str, err: impl std::fmt::Display) -> Self {
        Self::PlatformFailure {
            backend,
            message: err.to_string(),
        }
    }
}
