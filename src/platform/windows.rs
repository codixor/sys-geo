use crate::{GeoPoint, PermissionStatus, SysGeoError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::{
    Devices::Geolocation::{GeolocationAccessStatus, Geolocator},
    Foundation::{IAsyncOperation, TimeSpan},
    Security::Authorization::AppCapabilityAccess::{AppCapability, AppCapabilityAccessStatus},
    Win32::Foundation::{
        E_ACCESSDENIED, E_NOINTERFACE, ERROR_ACCESS_DISABLED_BY_POLICY, ERROR_PRIVILEGE_NOT_HELD,
        ERROR_TIMEOUT, REGDB_E_CLASSNOTREG,
    },
    core::{Error, RuntimeType, h},
};

const WINDOWS_BACKEND: &str = "windows";
static EXPLICIT_GRANT: AtomicBool = AtomicBool::new(false);

pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    require_grant(passive_access()?, EXPLICIT_GRANT.load(Ordering::Relaxed))?;
    let geolocator = Geolocator::new().map_err(map_windows_error)?;
    let operation = match timeout {
        Some(timeout) => geolocator.GetGeopositionAsyncWithAgeAndTimeout(
            TimeSpan { duration: 0 },
            duration_to_timespan(timeout),
        ),
        None => geolocator.GetGeopositionAsync(),
    }
    .map_err(map_windows_error)?;
    let geoposition = wait_for_operation(operation).await?;
    let coordinate = geoposition.Coordinate().map_err(map_windows_error)?;
    let latitude = coordinate.Latitude().map_err(map_windows_error)?;
    let longitude = coordinate.Longitude().map_err(map_windows_error)?;
    GeoPoint {
        latitude,
        longitude,
    }
    .validated()
    .map(Some)
}

#[expect(clippy::unused_async, reason = "uniform platform API")]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    Ok(passive_access()?.unwrap_or(PermissionStatus::Unknown))
}

fn passive_access() -> Result<Option<PermissionStatus>, SysGeoError> {
    match AppCapability::Create(h!("location")).and_then(|capability| capability.CheckAccess()) {
        Ok(status) => Ok(Some(map_permission_status(status))),
        Err(error) if matches!(error.code(), REGDB_E_CLASSNOTREG | E_NOINTERFACE) => {
            // Windows versions before 1903 lack the passive capability API.
            Ok(None)
        }
        Err(error) => Err(map_windows_error(error)),
    }
}

pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    let op = Geolocator::RequestAccessAsync().map_err(map_windows_error)?;
    let status = match wait_for_operation(op).await? {
        GeolocationAccessStatus::Allowed => PermissionStatus::Granted,
        GeolocationAccessStatus::Denied => PermissionStatus::Denied,
        _ => PermissionStatus::Unknown,
    };
    EXPLICIT_GRANT.store(status == PermissionStatus::Granted, Ordering::Relaxed);
    Ok(status)
}

async fn wait_for_operation<T: RuntimeType + 'static>(
    operation: IAsyncOperation<T>,
) -> Result<T, SysGeoError> {
    let guard = CancelOnDrop(&operation);
    let result = operation.clone().await;
    // Errors while registering or inspecting the operation may leave it running.
    if result.is_ok() {
        std::mem::forget(guard);
    }
    result.map_err(map_windows_error)
}

struct CancelOnDrop<'a, T: RuntimeType + 'static>(&'a IAsyncOperation<T>);

impl<T: RuntimeType + 'static> Drop for CancelOnDrop<'_, T> {
    fn drop(&mut self) {
        let _ = self.0.Cancel();
    }
}

fn require_grant(
    status: Option<PermissionStatus>,
    explicit_grant: bool,
) -> Result<(), SysGeoError> {
    match status {
        Some(PermissionStatus::Granted) => Ok(()),
        Some(PermissionStatus::Denied) => Err(SysGeoError::PermissionDenied),
        // On pre-1903 systems, require an explicit successful request in this
        // process. WinRT still checks current permission when acquiring the fix.
        None if explicit_grant => Ok(()),
        _ => Err(SysGeoError::PermissionRequired),
    }
}

fn map_permission_status(status: AppCapabilityAccessStatus) -> PermissionStatus {
    match status {
        AppCapabilityAccessStatus::Allowed => PermissionStatus::Granted,
        AppCapabilityAccessStatus::DeniedBySystem
        | AppCapabilityAccessStatus::DeniedByUser
        | AppCapabilityAccessStatus::NotDeclaredByApp => PermissionStatus::Denied,
        AppCapabilityAccessStatus::UserPromptRequired => PermissionStatus::Prompt,
        _ => PermissionStatus::Unknown,
    }
}

fn map_windows_error(error: Error) -> SysGeoError {
    let code = error.code();
    if code == E_ACCESSDENIED
        || code == ERROR_ACCESS_DISABLED_BY_POLICY.to_hresult()
        || code == ERROR_PRIVILEGE_NOT_HELD.to_hresult()
    {
        EXPLICIT_GRANT.store(false, Ordering::Relaxed);
        SysGeoError::PermissionDenied
    } else if code == ERROR_TIMEOUT.to_hresult() {
        SysGeoError::Timeout
    } else {
        SysGeoError::platform_failure(WINDOWS_BACKEND, error)
    }
}

fn duration_to_timespan(duration: Duration) -> TimeSpan {
    let ticks = duration.as_nanos() / 100;
    TimeSpan {
        duration: i64::try_from(ticks).unwrap_or(i64::MAX),
    }
}

#[cfg(test)]
#[path = "../../tests/unit/windows_backend_tests.rs"]
mod tests;
