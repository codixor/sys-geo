#![cfg(target_arch = "wasm32")]

use std::time::Duration;

use js_sys::Function;
use sys_geo::{
    PermissionStatus, SysGeoError, detect_with_timeout, permission_status, request_permission,
};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn browser_permission_status_is_typed() {
    match permission_status().await {
        Ok(
            PermissionStatus::Granted
            | PermissionStatus::Denied
            | PermissionStatus::Prompt
            | PermissionStatus::Unknown
            | PermissionStatus::Unsupported,
        )
        | Err(SysGeoError::BackendUnavailable(_) | SysGeoError::PlatformFailure { .. }) => {}
        Err(other) => panic!("unexpected browser permission status error: {other:?}"),
    }
}

#[wasm_bindgen_test(async)]
async fn browser_detect_with_timeout_is_typed() {
    let _stub = install_geolocation_stub(StubMode::Silent);
    assert!(matches!(
        detect_with_timeout(Duration::from_millis(10)).await,
        Err(SysGeoError::Timeout)
    ));
    assert_cleanup(1);
    deliver_late_callbacks();
}

#[wasm_bindgen_test(async)]
async fn browser_request_permission_uses_geolocation_and_maps_granted() {
    let _stub = install_geolocation_stub(StubMode::Granted);

    let status = request_permission()
        .await
        .expect("granted stub should succeed");

    assert_eq!(status, PermissionStatus::Granted);
    assert_eq!(stub_call_count(), Some(1.0));
}

#[wasm_bindgen_test(async)]
async fn browser_request_permission_uses_geolocation_and_maps_denied() {
    let _stub = install_geolocation_stub(StubMode::Denied);

    let status = request_permission()
        .await
        .expect("denied stub should still resolve");

    assert_eq!(status, PermissionStatus::Denied);
    assert_eq!(stub_call_count(), Some(1.0));
}

#[wasm_bindgen_test(async)]
async fn watch_handles_completion_registration_failure_and_late_delivery() {
    for mode in [StubMode::Granted, StubMode::Denied, StubMode::Throws] {
        let _stub = install_geolocation_stub(mode);
        let result = detect_with_timeout(Duration::from_secs(1)).await;
        match mode {
            StubMode::Granted => {
                assert_eq!(result.unwrap().unwrap().as_tuple(), (25.2048, 55.2708));
            }
            _ => assert!(matches!(result, Err(SysGeoError::PermissionDenied))),
        }
        assert_cleanup(u32::from(!matches!(mode, StubMode::Throws)));
        deliver_late_callbacks();
    }
}

#[wasm_bindgen_test]
fn dropping_pending_detection_clears_watch_immediately() {
    use std::{
        future::Future,
        task::{Context, Waker},
    };
    let _stub = install_geolocation_stub(StubMode::Silent);
    let mut pending = Box::pin(detect_with_timeout(Duration::from_secs(60)));
    assert!(
        pending
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    assert_eq!(stub_call_count(), Some(1.0));
    drop(pending);
    assert_cleanup(1);
    deliver_late_callbacks();
}

fn assert_cleanup(expected: u32) {
    assert_eq!(
        run_script("return window.__sysGeoCleared;").as_f64(),
        Some(f64::from(expected))
    );
}

fn deliver_late_callbacks() {
    run_script("window.__sysGeoLate();");
}

#[derive(Clone, Copy)]
enum StubMode {
    Granted,
    Denied,
    Throws,
    Silent,
}

struct GeolocationStubGuard;

impl Drop for GeolocationStubGuard {
    fn drop(&mut self) {
        run_script("window.__sysGeoRestore();");
    }
}

fn install_geolocation_stub(mode: StubMode) -> GeolocationStubGuard {
    let behavior = match mode {
        StubMode::Granted => "success({ coords: { latitude: 25.2048, longitude: 55.2708 } });",
        StubMode::Denied => "error({ code: 1, message: 'simulated denial' });",
        StubMode::Throws => "throw new DOMException('policy', 'NotAllowedError');",
        StubMode::Silent => "",
    };

    let script = format!(
        "(() => {{ \
           const geo = navigator.geolocation; \
           if (!geo) {{ throw new Error('navigator.geolocation is unavailable'); }} \
           const watch = geo.watchPosition, clear = geo.clearWatch; \
           window.__sysGeoRequestPermissionCallCount = 0; \
           window.__sysGeoCleared = 0; \
           window.__sysGeoRestore = () => {{ \
             geo.watchPosition = watch; geo.clearWatch = clear; \
             delete window.__sysGeoLate; delete window.__sysGeoRestore; \
             delete window.__sysGeoCleared; delete window.__sysGeoRequestPermissionCallCount; \
           }}; \
           geo.clearWatch = (id) => {{ if (id !== 71) throw new Error('wrong watch'); window.__sysGeoCleared++; }}; \
           geo.watchPosition = function(success, error) {{ \
             window.__sysGeoRequestPermissionCallCount++; \
             window.__sysGeoLate = () => {{ success(null); error({{code: 1}}); }}; \
             {behavior} return 71; \
           }}; \
         }})()"
    );
    run_script(&script);
    GeolocationStubGuard
}

fn stub_call_count() -> Option<f64> {
    run_script("return window.__sysGeoRequestPermissionCallCount || 0;").as_f64()
}

fn run_script(source: &str) -> wasm_bindgen::JsValue {
    Function::new_no_args(source)
        .call0(&wasm_bindgen::JsValue::NULL)
        .expect("browser script should execute")
}
