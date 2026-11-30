use crate::{GeoPoint, PermissionStatus, SysGeoError};
use std::time::Duration;

#[allow(clippy::unused_async)]
pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    let _ = timeout;
    Err(SysGeoError::BackendUnavailable(
        "system geolocation is not supported on this target yet",
    ))
}

#[allow(clippy::unused_async)]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    Ok(PermissionStatus::Unsupported)
}

#[allow(clippy::unused_async)]
pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    Ok(PermissionStatus::Unsupported)
}
