use crate::{GeoPoint, PermissionStatus, SysGeoError};
use std::time::Duration;
use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, PositionStatus};
use windows::Foundation::TimeSpan;

const WINDOWS_BACKEND: &str = "windows";

pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    let access = Geolocator::RequestAccessAsync()
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?
        .await
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;

    map_access_status(access)?;

    let geolocator =
        Geolocator::new().map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;

    let geoposition = match timeout {
        Some(timeout) => geolocator
            .GetGeopositionAsyncWithAgeAndTimeout(
                TimeSpan { duration: 0 },
                duration_to_timespan(timeout),
            )
            .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?
            .await
            .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?,
        None => geolocator
            .GetGeopositionAsync()
            .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?
            .await
            .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?,
    };

    let coordinate = geoposition
        .Coordinate()
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;
    let latitude = coordinate
        .Latitude()
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;
    let longitude = coordinate
        .Longitude()
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;

    checked_point(latitude, longitude)
}

#[expect(
    clippy::unused_async,
    reason = "all platform backends implement the same async API"
)]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    let geolocator =
        Geolocator::new().map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;
    let status = geolocator
        .LocationStatus()
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;

    map_permission_status(status)
}

pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    let access = Geolocator::RequestAccessAsync()
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?
        .await
        .map_err(|err| SysGeoError::platform_failure(WINDOWS_BACKEND, err))?;

    map_requested_permission_status(access)
}

fn checked_point(latitude: f64, longitude: f64) -> Result<Option<GeoPoint>, SysGeoError> {
    if !latitude.is_finite()
        || !longitude.is_finite()
        || !(-90.0..=90.0).contains(&latitude)
        || !(-180.0..=180.0).contains(&longitude)
    {
        return Err(SysGeoError::InvalidCoordinates);
    }

    Ok(Some(GeoPoint {
        latitude,
        longitude,
    }))
}

fn duration_to_timespan(duration: Duration) -> TimeSpan {
    let ticks = duration.as_nanos() / 100;
    let duration = i64::try_from(ticks).unwrap_or(i64::MAX);
    TimeSpan { duration }
}

fn map_access_status(status: GeolocationAccessStatus) -> Result<(), SysGeoError> {
    match status {
        status if status == GeolocationAccessStatus::Allowed => Ok(()),
        status if status == GeolocationAccessStatus::Denied => Err(SysGeoError::PermissionDenied),
        status if status == GeolocationAccessStatus::Unspecified => {
            Err(SysGeoError::PermissionRequired)
        }
        _ => Err(SysGeoError::platform_failure(
            WINDOWS_BACKEND,
            "location access status is unknown",
        )),
    }
}

fn map_requested_permission_status(
    status: GeolocationAccessStatus,
) -> Result<PermissionStatus, SysGeoError> {
    match status {
        status if status == GeolocationAccessStatus::Allowed => Ok(PermissionStatus::Granted),
        status if status == GeolocationAccessStatus::Denied => Ok(PermissionStatus::Denied),
        status if status == GeolocationAccessStatus::Unspecified => Ok(PermissionStatus::Prompt),
        _ => Err(SysGeoError::platform_failure(
            WINDOWS_BACKEND,
            "location access status is unknown",
        )),
    }
}

fn map_permission_status(status: PositionStatus) -> Result<PermissionStatus, SysGeoError> {
    if status == PositionStatus::Disabled {
        return Ok(PermissionStatus::Denied);
    }
    if status == PositionStatus::NotInitialized {
        return Ok(PermissionStatus::Prompt);
    }
    if status == PositionStatus::NotAvailable {
        return Ok(PermissionStatus::Unsupported);
    }
    if status == PositionStatus::Ready
        || status == PositionStatus::Initializing
        || status == PositionStatus::NoData
    {
        return Ok(PermissionStatus::Granted);
    }

    Err(SysGeoError::platform_failure(
        WINDOWS_BACKEND,
        "location status is unknown",
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/windows_backend_tests.rs"]
mod tests;
