#![allow(unsafe_code)]
#![allow(non_snake_case)]

use crate::{GeoPoint, PermissionStatus, SysGeoError};
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::ProtocolObject,
};
use objc2_core_location::{
    CLAuthorizationStatus, CLError, CLLocation, CLLocationManager, CLLocationManagerDelegate,
    kCLLocationAccuracyNearestTenMeters,
};
use objc2_foundation::{
    NSArray, NSDate, NSDefaultRunLoopMode, NSError, NSObject, NSObjectProtocol, NSRunLoop,
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const APPLE_BACKEND: &str = "apple";
const DEFAULT_FIX_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_PERMISSION_TIMEOUT: Duration = Duration::from_secs(30);
const RUN_LOOP_SLICE: Duration = Duration::from_millis(50);

#[derive(Debug, Default)]
struct CallbackState {
    authorization: Option<CLAuthorizationStatus>,
    outcome: Option<Result<Option<GeoPoint>, SysGeoError>>,
}

#[derive(Debug)]
struct LocationDelegateIvars {
    shared: Arc<Mutex<CallbackState>>,
}

define_class!(
    // SAFETY:
    // - `NSObject` has no additional subclassing requirements.
    // - The delegate does not implement `Drop`.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = LocationDelegateIvars]
    struct LocationDelegate;

    // SAFETY: `NSObjectProtocol` has no extra safety requirements.
    unsafe impl NSObjectProtocol for LocationDelegate {}

    // SAFETY: `CLLocationManagerDelegate` has no extra safety requirements.
    unsafe impl CLLocationManagerDelegate for LocationDelegate {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn locationManager_didUpdateLocations(
            &self,
            _manager: &CLLocationManager,
            locations: &NSArray<CLLocation>,
        ) {
            let outcome = locations
                .lastObject()
                .ok_or_else(|| {
                    SysGeoError::platform_failure(
                        APPLE_BACKEND,
                        "Core Location returned an empty update",
                    )
                })
                .and_then(|location| validate_location(&location))
                .map(Some);
            store_outcome(&self.ivars().shared, outcome);
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn locationManager_didFailWithError(&self, _manager: &CLLocationManager, error: &NSError) {
            store_outcome(&self.ivars().shared, map_core_location_error(error));
        }

        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn locationManagerDidChangeAuthorization(&self, manager: &CLLocationManager) {
            // SAFETY: `manager` is a valid `CLLocationManager` from Core Location.
            let status = unsafe { manager.authorizationStatus() };
            store_authorization(&self.ivars().shared, status);
        }

        #[allow(deprecated)]
        #[unsafe(method(locationManager:didChangeAuthorizationStatus:))]
        fn locationManager_didChangeAuthorizationStatus(
            &self,
            _manager: &CLLocationManager,
            status: CLAuthorizationStatus,
        ) {
            store_authorization(&self.ivars().shared, status);
        }
    }
);

impl LocationDelegate {
    fn new(mtm: MainThreadMarker, shared: Arc<Mutex<CallbackState>>) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(LocationDelegateIvars { shared });
        // SAFETY: The signature of `NSObject`'s `init` method is correct.
        unsafe { msg_send![super(this), init] }
    }
}

#[allow(clippy::unused_async)]
pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    detect_inner(timeout)
}

#[allow(clippy::unused_async)]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    Ok(permission_status_inner())
}

#[allow(clippy::unused_async)]
pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    request_permission_inner()
}

fn detect_inner(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    let mtm = MainThreadMarker::new().ok_or_else(main_thread_required)?;
    // SAFETY: This is a pure Core Location class query.
    if unsafe { !CLLocationManager::locationServicesEnabled_class() } {
        return Err(SysGeoError::PermissionDenied);
    }

    // SAFETY: `CLLocationManager::new` is the generated Objective-C constructor.
    let manager = unsafe { CLLocationManager::new() };
    let initial_status = current_authorization_status(&manager);
    if is_denied_status(initial_status) {
        return Err(SysGeoError::PermissionDenied);
    }

    let shared = Arc::new(Mutex::new(CallbackState {
        authorization: Some(initial_status),
        outcome: None,
    }));
    let delegate = LocationDelegate::new(mtm, Arc::clone(&shared));

    // SAFETY:
    // - The retained delegate outlives the weak assignment for the full request.
    // - The accuracy constant is provided by Core Location.
    unsafe {
        manager.setDesiredAccuracy(kCLLocationAccuracyNearestTenMeters);
        manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        manager.requestLocation();
    }

    let deadline = Instant::now() + timeout.unwrap_or(DEFAULT_FIX_TIMEOUT);
    let result = loop {
        if let Some(result) = take_outcome(&shared) {
            break result;
        }

        let status = current_recorded_status(&shared)
            .unwrap_or_else(|| current_authorization_status(&manager));
        if is_denied_status(status) {
            break Err(SysGeoError::PermissionDenied);
        }

        if Instant::now() >= deadline {
            break if status == CLAuthorizationStatus::NotDetermined {
                Err(SysGeoError::PermissionRequired)
            } else {
                Err(SysGeoError::Timeout)
            };
        }

        pump_run_loop(deadline.saturating_duration_since(Instant::now()));
    };

    // SAFETY: Clearing the weak delegate before dropping the retained Rust-side
    // object avoids future callbacks targeting an object we no longer keep alive.
    unsafe {
        manager.setDelegate(None);
    }

    result
}

fn permission_status_inner() -> PermissionStatus {
    // SAFETY: These are pure Core Location class queries.
    if unsafe { !CLLocationManager::locationServicesEnabled_class() } {
        return PermissionStatus::Denied;
    }

    #[allow(deprecated)]
    let status = unsafe { CLLocationManager::authorizationStatus_class() };
    map_permission_status(status)
}

fn request_permission_inner() -> Result<PermissionStatus, SysGeoError> {
    let mtm = MainThreadMarker::new().ok_or_else(main_thread_required)?;
    // SAFETY: This is a pure Core Location class query.
    if unsafe { !CLLocationManager::locationServicesEnabled_class() } {
        return Ok(PermissionStatus::Denied);
    }

    // SAFETY: `CLLocationManager::new` is the generated Objective-C constructor.
    let manager = unsafe { CLLocationManager::new() };
    let initial_status = current_authorization_status(&manager);
    let initial_permission = map_permission_status(initial_status);
    if initial_permission != PermissionStatus::Prompt {
        return Ok(initial_permission);
    }

    let shared = Arc::new(Mutex::new(CallbackState {
        authorization: Some(initial_status),
        outcome: None,
    }));
    let delegate = LocationDelegate::new(mtm, Arc::clone(&shared));

    // SAFETY:
    // - The retained delegate outlives the weak assignment for the full request.
    // - `requestWhenInUseAuthorization` is the canonical explicit permission prompt.
    unsafe {
        manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        manager.requestWhenInUseAuthorization();
    }

    let deadline = Instant::now() + DEFAULT_PERMISSION_TIMEOUT;
    let result = loop {
        let status = current_recorded_status(&shared)
            .unwrap_or_else(|| current_authorization_status(&manager));
        let permission = map_permission_status(status);
        if permission != PermissionStatus::Prompt {
            break Ok(permission);
        }

        if Instant::now() >= deadline {
            break Ok(PermissionStatus::Prompt);
        }

        pump_run_loop(deadline.saturating_duration_since(Instant::now()));
    };

    // SAFETY: Clearing the weak delegate before dropping the retained Rust-side
    // object avoids future callbacks targeting an object we no longer keep alive.
    unsafe {
        manager.setDelegate(None);
    }

    result
}

fn current_authorization_status(manager: &CLLocationManager) -> CLAuthorizationStatus {
    // SAFETY: `manager` is a live `CLLocationManager`.
    unsafe { manager.authorizationStatus() }
}

fn current_recorded_status(shared: &Arc<Mutex<CallbackState>>) -> Option<CLAuthorizationStatus> {
    lock_state(shared).authorization
}

fn take_outcome(
    shared: &Arc<Mutex<CallbackState>>,
) -> Option<Result<Option<GeoPoint>, SysGeoError>> {
    lock_state(shared).outcome.take()
}

fn store_authorization(shared: &Arc<Mutex<CallbackState>>, status: CLAuthorizationStatus) {
    lock_state(shared).authorization = Some(status);
}

fn store_outcome(
    shared: &Arc<Mutex<CallbackState>>,
    outcome: Result<Option<GeoPoint>, SysGeoError>,
) {
    let mut state = lock_state(shared);
    if state.outcome.is_none() {
        state.outcome = Some(outcome);
    }
}

fn lock_state(shared: &Arc<Mutex<CallbackState>>) -> std::sync::MutexGuard<'_, CallbackState> {
    shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn pump_run_loop(remaining: Duration) {
    let slice = remaining.min(RUN_LOOP_SLICE).as_secs_f64();
    let run_loop = NSRunLoop::currentRunLoop();
    let limit = NSDate::dateWithTimeIntervalSinceNow(slice);
    // SAFETY: `NSDefaultRunLoopMode` is a Foundation-provided global constant.
    let _ = run_loop.runMode_beforeDate(unsafe { NSDefaultRunLoopMode }, &limit);
}

fn validate_location(location: &CLLocation) -> Result<GeoPoint, SysGeoError> {
    // SAFETY: `location` is a valid `CLLocation` instance received from Core Location.
    let coordinate = unsafe { location.coordinate() };
    // SAFETY: Apple exposes this as the canonical validity helper for the struct.
    if !unsafe { coordinate.is_valid() } {
        return Err(SysGeoError::InvalidCoordinates);
    }

    let latitude = coordinate.latitude;
    let longitude = coordinate.longitude;
    let latitude_ok = latitude.is_finite() && (-90.0..=90.0).contains(&latitude);
    let longitude_ok = longitude.is_finite() && (-180.0..=180.0).contains(&longitude);
    if !(latitude_ok && longitude_ok) {
        return Err(SysGeoError::InvalidCoordinates);
    }

    Ok(GeoPoint {
        latitude,
        longitude,
    })
}

fn map_permission_status(status: CLAuthorizationStatus) -> PermissionStatus {
    if status == CLAuthorizationStatus::AuthorizedAlways
        || status == CLAuthorizationStatus::AuthorizedWhenInUse
    {
        return PermissionStatus::Granted;
    }
    if status == CLAuthorizationStatus::Denied || status == CLAuthorizationStatus::Restricted {
        return PermissionStatus::Denied;
    }
    if status == CLAuthorizationStatus::NotDetermined {
        return PermissionStatus::Prompt;
    }

    PermissionStatus::Unsupported
}

fn is_denied_status(status: CLAuthorizationStatus) -> bool {
    status == CLAuthorizationStatus::Denied || status == CLAuthorizationStatus::Restricted
}

fn map_core_location_error(error: &NSError) -> Result<Option<GeoPoint>, SysGeoError> {
    let code = CLError(error.code());
    if code == CLError::Denied || code == CLError::PromptDeclined {
        return Err(SysGeoError::PermissionDenied);
    }
    if code == CLError::LocationUnknown {
        return Ok(None);
    }

    Err(SysGeoError::platform_failure(
        APPLE_BACKEND,
        error.localizedDescription(),
    ))
}

fn main_thread_required() -> SysGeoError {
    SysGeoError::platform_failure(
        APPLE_BACKEND,
        "Core Location detection must run on the main thread",
    )
}
