#![cfg(target_arch = "wasm32")]

use std::time::Duration;

use js_sys::Function;
use sys_geo::{
    GeoPoint, PermissionStatus, SysGeoError, detect_with_timeout, permission_status,
    request_permission,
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
            | PermissionStatus::Unsupported,
        )
        | Err(SysGeoError::BackendUnavailable(_) | SysGeoError::PlatformFailure { .. }) => {}
        Err(other) => panic!("unexpected browser permission status error: {other:?}"),
    }
}

#[wasm_bindgen_test(async)]
async fn browser_detect_with_timeout_is_typed() {
    match detect_with_timeout(Duration::from_millis(50)).await {
        Ok(Some(point)) => assert_valid_point(point),
        Ok(None) => {}
        Err(
            SysGeoError::PermissionDenied
            | SysGeoError::Timeout
            | SysGeoError::InvalidCoordinates
            | SysGeoError::BackendUnavailable(_)
            | SysGeoError::PlatformFailure { .. },
        ) => {}
        Err(other) => panic!("unexpected browser detect error: {other:?}"),
    }
}

#[wasm_bindgen_test(async)]
async fn browser_request_permission_uses_geolocation_and_maps_granted() {
    let _stub = install_geolocation_stub(StubMode::Granted);

    let status = request_permission()
        .await
        .expect("granted stub should succeed");

    assert_eq!(status, PermissionStatus::Granted);
    assert_eq!(stub_call_count(), 1);
}

#[wasm_bindgen_test(async)]
async fn browser_request_permission_uses_geolocation_and_maps_denied() {
    let _stub = install_geolocation_stub(StubMode::Denied);

    let status = request_permission()
        .await
        .expect("denied stub should still resolve");

    assert_eq!(status, PermissionStatus::Denied);
    assert_eq!(stub_call_count(), 1);
}

fn assert_valid_point(point: GeoPoint) {
    assert!((-90.0..=90.0).contains(&point.latitude));
    assert!((-180.0..=180.0).contains(&point.longitude));
}

#[derive(Clone, Copy)]
enum StubMode {
    Granted,
    Denied,
}

struct GeolocationStubGuard;

impl Drop for GeolocationStubGuard {
    fn drop(&mut self) {
        run_script(
            "if (window.__sysGeoRestoreGetCurrentPosition) { \
               window.__sysGeoRestoreGetCurrentPosition(); \
             }",
        );
    }
}

fn install_geolocation_stub(mode: StubMode) -> GeolocationStubGuard {
    let behavior = match mode {
        StubMode::Granted => "success({ coords: { latitude: 25.2048, longitude: 55.2708 } });",
        StubMode::Denied => "error({ code: 1, message: 'simulated geolocation denial' });",
    };

    let script = format!(
        "(() => {{ \
           const geo = navigator.geolocation; \
           if (!geo) {{ throw new Error('navigator.geolocation is unavailable'); }} \
           const original = geo.getCurrentPosition.bind(geo); \
           window.__sysGeoRequestPermissionCallCount = 0; \
           window.__sysGeoRestoreGetCurrentPosition = () => {{ \
             geo.getCurrentPosition = original; \
             delete window.__sysGeoRestoreGetCurrentPosition; \
             delete window.__sysGeoRequestPermissionCallCount; \
           }}; \
           geo.getCurrentPosition = function(success, error, options) {{ \
             void options; \
             window.__sysGeoRequestPermissionCallCount += 1; \
             {behavior} \
           }}; \
         }})()"
    );
    run_script(&script);
    GeolocationStubGuard
}

fn stub_call_count() -> u32 {
    run_script("return window.__sysGeoRequestPermissionCallCount || 0;")
        .as_f64()
        .expect("stub call count should be numeric") as u32
}

fn run_script(source: &str) -> wasm_bindgen::JsValue {
    Function::new_no_args(source)
        .call0(&wasm_bindgen::JsValue::NULL)
        .expect("browser script should execute")
}
