#![allow(unsafe_code)]
#![allow(non_snake_case)]

use crate::{GeoPoint, PermissionStatus, SysGeoError, deadline};
use dispatch2::{DispatchQueue, MainThreadBound};
use futures_channel::oneshot;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::ProtocolObject, sel,
};
use objc2_core_location::{
    CLAuthorizationStatus, CLError, CLLocation, CLLocationManager, CLLocationManagerDelegate,
    kCLErrorDomain, kCLLocationAccuracyNearestTenMeters,
};
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use std::{cell::Cell, time::Duration};

const APPLE_BACKEND: &str = "apple";
const DEFAULT_FIX_TIMEOUT: Duration = Duration::from_secs(15);
const DEFAULT_PERMISSION_TIMEOUT: Duration = Duration::from_secs(30);

type ResultSender<T> = oneshot::Sender<Result<T, SysGeoError>>;

enum Reply {
    Fix(ResultSender<Option<GeoPoint>>),
    Permission(ResultSender<PermissionStatus>),
}

impl Reply {
    // Keep the sender only while the requested operation can make progress.
    fn authorization(self, status: PermissionStatus) -> Option<Self> {
        match self {
            Self::Fix(_) if status == PermissionStatus::Granted => Some(self),
            Self::Permission(_) if status == PermissionStatus::Prompt => Some(self),
            Self::Fix(sender) => {
                let error = match status {
                    PermissionStatus::Denied => SysGeoError::PermissionDenied,
                    PermissionStatus::Prompt => SysGeoError::PermissionRequired,
                    _ => {
                        SysGeoError::platform_failure(APPLE_BACKEND, "unknown authorization status")
                    }
                };
                let _ = sender.send(Err(error));
                None
            }
            Self::Permission(sender) => {
                let _ = sender.send(Ok(status));
                None
            }
        }
    }
}

struct LocationDelegateIvars {
    reply: Cell<Option<Reply>>,
}

define_class!(
    // SAFETY: NSObject has no additional subclassing requirements.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = LocationDelegateIvars]
    struct LocationDelegate;

    // SAFETY: NSObjectProtocol has no extra safety requirements.
    unsafe impl NSObjectProtocol for LocationDelegate {}

    // SAFETY: The manager and its delegate are created on the main queue. Core Location
    // delivers callbacks on the run loop of the thread that created the manager.
    unsafe impl CLLocationManagerDelegate for LocationDelegate {
        #[unsafe(method(locationManager:didUpdateLocations:))]
        fn locationManager_didUpdateLocations(
            &self,
            manager: &CLLocationManager,
            locations: &NSArray<CLLocation>,
        ) {
            self.update_authorization(current_permission(manager));
            match self.ivars().reply.take() {
                Some(Reply::Fix(sender)) => {
                    let result = locations
                        .lastObject()
                        .map(|location| validate_location(&location))
                        .transpose();
                    let _ = sender.send(result);
                }
                remaining => self.ivars().reply.set(remaining),
            }
        }

        #[unsafe(method(locationManager:didFailWithError:))]
        fn locationManager_didFailWithError(&self, manager: &CLLocationManager, error: &NSError) {
            let failure = map_core_location_error(error);
            if matches!(failure, Err(SysGeoError::PermissionDenied)) {
                self.update_authorization(PermissionStatus::Denied);
                return;
            }
            self.update_authorization(current_permission(manager));
            match self.ivars().reply.take() {
                Some(Reply::Fix(sender)) => {
                    let _ = sender.send(failure);
                }
                Some(Reply::Permission(sender)) => {
                    // An older macOS can deliver the implicit prompt's result as a failure.
                    match failure {
                        Err(other) => {
                            let _ = sender.send(Err(other));
                        }
                        Ok(_) => self.ivars().reply.set(Some(Reply::Permission(sender))),
                    }
                }
                None => {}
            }
        }

        #[unsafe(method(locationManagerDidChangeAuthorization:))]
        fn locationManagerDidChangeAuthorization(&self, manager: &CLLocationManager) {
            self.update_authorization(current_permission(manager));
        }

        #[allow(deprecated)]
        #[unsafe(method(locationManager:didChangeAuthorizationStatus:))]
        fn locationManager_didChangeAuthorizationStatus(
            &self,
            _manager: &CLLocationManager,
            status: CLAuthorizationStatus,
        ) {
            self.update_authorization(map_permission_status(status));
        }
    }
);

impl LocationDelegate {
    fn new(mtm: MainThreadMarker, reply: Reply) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(LocationDelegateIvars {
            reply: Cell::new(Some(reply)),
        });
        // SAFETY: This is NSObject's designated initializer.
        unsafe { msg_send![super(this), init] }
    }

    fn update_authorization(&self, status: PermissionStatus) {
        let reply = &self.ivars().reply;
        reply.set(
            reply
                .take()
                .and_then(|pending| pending.authorization(status)),
        );
    }
}

struct ActiveRequest {
    manager: Retained<CLLocationManager>,
    // Core Location keeps a weak reference to this object.
    _delegate: Retained<LocationDelegate>,
    location_updates: bool,
}

impl ActiveRequest {
    fn start(mtm: MainThreadMarker, reply: Reply) -> Option<Self> {
        // SAFETY: Constructed on the main run loop for delegate delivery.
        let manager = unsafe { CLLocationManager::new() };
        let reply = reply.authorization(current_permission(&manager))?;
        let needs_fix = matches!(reply, Reply::Fix(_));
        let delegate = LocationDelegate::new(mtm, reply);
        let explicit_prompt = manager.respondsToSelector(sel!(requestWhenInUseAuthorization));
        // SAFETY: The retained delegate is owned until the weak reference is cleared in Drop.
        // All optional selectors are tested against this manager at runtime.
        unsafe {
            manager.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            if needs_fix {
                manager.setDesiredAccuracy(kCLLocationAccuracyNearestTenMeters);
                if manager.respondsToSelector(sel!(requestLocation)) {
                    manager.requestLocation();
                } else {
                    // macOS before 10.14: stop after the first update.
                    manager.startUpdatingLocation();
                }
            } else if explicit_prompt {
                manager.requestWhenInUseAuthorization();
            } else {
                // macOS before 10.15 requests permission when updates first start.
                manager.startUpdatingLocation();
            }
        }
        Some(Self {
            manager,
            _delegate: delegate,
            location_updates: needs_fix || !explicit_prompt,
        })
    }
}

impl Drop for ActiveRequest {
    fn drop(&mut self) {
        // SAFETY: This guard is destroyed on the creating queue. Clearing the weak
        // delegate first also makes late callbacks harmless.
        unsafe {
            self.manager.setDelegate(None);
            if self.location_updates {
                self.manager.stopUpdatingLocation();
            }
        }
    }
}

// The Rust future may be dropped on any executor thread. MainThreadBound alone
// synchronously dispatches its destructor. Queue it asynchronously on cancellation.
struct RequestGuard(Option<MainThreadBound<ActiveRequest>>);

impl Drop for RequestGuard {
    fn drop(&mut self) {
        if let Some(request) = self.0.take() {
            if MainThreadMarker::new().is_some() {
                drop(request);
            } else {
                DispatchQueue::main().exec_async(move || drop(request));
            }
        }
    }
}

fn schedule(reply: Reply, started: oneshot::Sender<RequestGuard>) {
    DispatchQueue::main().exec_async(move || {
        if started.is_canceled() {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            // Hosts must service the main queue from their main thread.
            return;
        };
        let request = ActiveRequest::start(mtm, reply).map(|r| MainThreadBound::new(r, mtm));
        let _ = started.send(RequestGuard(request));
    });
}

async fn run_request<T, G>(
    start: impl FnOnce(ResultSender<T>, oneshot::Sender<G>),
) -> Result<T, SysGeoError> {
    let (sender, receiver) = oneshot::channel();
    let (started, guard) = oneshot::channel();
    start(sender, started);
    // The request retains its manager/delegate across the wait and releases both on
    // success, failure, timeout, or future drop. Dropping before setup skips that work.
    let _guard = guard.await.map_err(channel_closed)?;
    receiver.await.map_err(channel_closed)?
}

fn channel_closed(error: oneshot::Canceled) -> SysGeoError {
    SysGeoError::platform_failure(APPLE_BACKEND, error)
}

pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    let fix = run_request(|sender, guard| schedule(Reply::Fix(sender), guard));
    if timeout.is_some() {
        // The public timed entry point already bounds the entire operation.
        fix.await
    } else {
        deadline::within(DEFAULT_FIX_TIMEOUT, fix).await
    }
}

#[allow(clippy::unused_async)]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    // A direct, prompt-free class query also works in command-line tools without a run loop.
    Ok(map_permission_status(class_authorization_status()))
}

pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    let permission = run_request(|sender, guard| schedule(Reply::Permission(sender), guard));
    deadline::within(DEFAULT_PERMISSION_TIMEOUT, permission).await
}

fn current_permission(manager: &CLLocationManager) -> PermissionStatus {
    let status = authorization_status_for_runtime(
        manager.respondsToSelector(sel!(authorizationStatus)),
        // SAFETY: The instance selector exists on this runtime (iOS 14 / macOS 11 onward).
        || unsafe { manager.authorizationStatus() },
        class_authorization_status,
    );
    map_permission_status(status)
}

fn authorization_status_for_runtime(
    has_instance_selector: bool,
    instance_status: impl FnOnce() -> CLAuthorizationStatus,
    class_status: impl FnOnce() -> CLAuthorizationStatus,
) -> CLAuthorizationStatus {
    if has_instance_selector {
        instance_status()
    } else {
        class_status()
    }
}

#[allow(deprecated)]
fn class_authorization_status() -> CLAuthorizationStatus {
    // SAFETY: The class query is available across all supported deployment targets.
    unsafe { CLLocationManager::authorizationStatus_class() }
}

fn map_permission_status(status: CLAuthorizationStatus) -> PermissionStatus {
    match status {
        CLAuthorizationStatus::AuthorizedAlways | CLAuthorizationStatus::AuthorizedWhenInUse => {
            PermissionStatus::Granted
        }
        CLAuthorizationStatus::Denied | CLAuthorizationStatus::Restricted => {
            PermissionStatus::Denied
        }
        CLAuthorizationStatus::NotDetermined => PermissionStatus::Prompt,
        _ => PermissionStatus::Unknown,
    }
}

fn validate_location(location: &CLLocation) -> Result<GeoPoint, SysGeoError> {
    // SAFETY: The delegate received a valid CLLocation.
    let (coordinate, accuracy) = unsafe { (location.coordinate(), location.horizontalAccuracy()) };
    if !accuracy.is_finite() || accuracy < 0.0 {
        return Err(SysGeoError::InvalidCoordinates);
    }
    GeoPoint {
        latitude: coordinate.latitude,
        longitude: coordinate.longitude,
    }
    .validated()
}

fn map_core_location_error(error: &NSError) -> Result<Option<GeoPoint>, SysGeoError> {
    // SAFETY: The framework exports this domain constant on all supported systems.
    if error.domain().isEqualToString(unsafe { kCLErrorDomain }) {
        match CLError(error.code()) {
            CLError::Denied | CLError::PromptDeclined => return Err(SysGeoError::PermissionDenied),
            CLError::LocationUnknown => return Ok(None),
            _ => {}
        }
    }
    Err(SysGeoError::platform_failure(
        APPLE_BACKEND,
        error.localizedDescription(),
    ))
}

#[cfg(test)]
#[path = "../../tests/unit/apple_backend_tests.rs"]
mod tests;
