use super::*;
use objc2::AnyThread;
use objc2_core_location::CLLocationCoordinate2D;
use objc2_foundation::{NSDate, NSString};
use std::{
    future::Future,
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
};

#[test]
fn validates_accuracy_on_synthetic_core_location_fixes() {
    let make_location = |accuracy| {
        // SAFETY: Synthetic location and timestamp. No manager or device service is used.
        unsafe {
            CLLocation::initWithCoordinate_altitude_horizontalAccuracy_verticalAccuracy_timestamp(
                CLLocation::alloc(),
                CLLocationCoordinate2D {
                    latitude: 12.0,
                    longitude: -40.0,
                },
                0.0,
                accuracy,
                0.0,
                &NSDate::date(),
            )
        }
    };
    for accuracy in [-1.0, f64::NEG_INFINITY, f64::INFINITY, f64::NAN] {
        assert!(matches!(
            validate_location(&make_location(accuracy)),
            Err(SysGeoError::InvalidCoordinates)
        ));
    }
    assert_eq!(
        validate_location(&make_location(0.0)).unwrap().as_tuple(),
        (12.0, -40.0)
    );
}

#[test]
fn selects_the_authorization_query_available_at_runtime() {
    let legacy = authorization_status_for_runtime(
        false,
        || panic!("sent an unavailable instance selector"),
        || CLAuthorizationStatus::Denied,
    );
    assert_eq!(legacy, CLAuthorizationStatus::Denied);

    let modern = authorization_status_for_runtime(
        true,
        || CLAuthorizationStatus::AuthorizedWhenInUse,
        || panic!("used the legacy class selector on a modern runtime"),
    );
    assert_eq!(modern, CLAuthorizationStatus::AuthorizedWhenInUse);
}

#[test]
fn unknown_authorization_fails_closed() {
    let unknown = map_permission_status(CLAuthorizationStatus(999));
    assert_eq!(unknown, PermissionStatus::Unknown);
    let (sender, receiver) = oneshot::channel();
    assert!(Reply::Fix(sender).authorization(unknown).is_none());
    assert!(matches!(
        pollster::block_on(receiver),
        Ok(Err(SysGeoError::PlatformFailure { .. }))
    ));
}

#[test]
fn only_core_location_can_report_an_absent_fix_or_denial_by_code() {
    // SAFETY: Core Location exports its domain for the lifetime of the process.
    let domain = unsafe { kCLErrorDomain };
    let denied = NSError::new(CLError::Denied.0, domain);
    assert!(matches!(
        map_core_location_error(&denied),
        Err(SysGeoError::PermissionDenied)
    ));
    let missing = NSError::new(CLError::LocationUnknown.0, domain);
    assert!(matches!(map_core_location_error(&missing), Ok(None)));
    let foreign = NSError::new(
        CLError::LocationUnknown.0,
        &NSString::from_str("test.other"),
    );
    assert!(matches!(
        map_core_location_error(&foreign),
        Err(SysGeoError::PlatformFailure { .. })
    ));
}

#[derive(Default)]
struct WakeCount(AtomicUsize);
impl Wake for WakeCount {
    fn wake(self: Arc<Self>) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

#[test]
fn revocation_wakes_a_pending_fix_and_denies_it() {
    let reply = Cell::new(None);
    let mut fix = pin!(run_request(|sender, guard| {
        reply.set(Reply::Fix(sender).authorization(PermissionStatus::Granted));
        guard.send(()).unwrap();
    }));
    let calls = Arc::new(WakeCount::default());
    let waker = Waker::from(Arc::clone(&calls));
    let mut cx = Context::from_waker(&waker);
    assert!(fix.as_mut().poll(&mut cx).is_pending());
    assert!(
        reply
            .take()
            .unwrap()
            .authorization(PermissionStatus::Denied)
            .is_none()
    );
    assert!(calls.0.load(Ordering::Relaxed) > 0);
    assert!(matches!(
        fix.as_mut().poll(&mut cx),
        Poll::Ready(Err(SysGeoError::PermissionDenied))
    ));
}

#[test]
fn cancellation_releases_the_guard_and_ignores_late_delivery() {
    let guard = Arc::new(());
    let mut late = None;
    {
        let mut operation = pin!(run_request(
            |sender: ResultSender<PermissionStatus>, started| {
                late = Some(sender);
                started.send(Arc::clone(&guard)).unwrap();
            }
        ));
        assert!(
            operation
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        assert_eq!(Arc::strong_count(&guard), 2);
    }
    assert_eq!(Arc::strong_count(&guard), 1);
    assert!(late.unwrap().send(Ok(PermissionStatus::Granted)).is_err());
}
