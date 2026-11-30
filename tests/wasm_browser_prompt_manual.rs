#![cfg(target_arch = "wasm32")]

use std::time::Duration;

use sys_geo::{
    PermissionStatus, SysGeoError, detect_with_timeout, permission_status, request_permission,
};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};

wasm_bindgen_test_configure!(run_in_browser);

#[wasm_bindgen_test(async)]
async fn browser_request_permission_manual_prompt_flow() {
    let initial = permission_status()
        .await
        .expect("manual Docker prompt proof needs a queryable browser permission state");
    assert_eq!(
        initial,
        PermissionStatus::Prompt,
        "manual Docker prompt proof requires a fresh browser permission prompt; got {initial:?} instead",
    );

    let requested = request_permission()
        .await
        .expect("manual Docker prompt proof should resolve after the browser prompt is answered");
    assert!(
        matches!(
            requested,
            PermissionStatus::Granted | PermissionStatus::Denied
        ),
        "manual Docker prompt proof should end in Granted or Denied, got {requested:?}",
    );

    match requested {
        PermissionStatus::Granted => match detect_with_timeout(Duration::from_secs(5)).await {
            Ok(Some(point)) => {
                assert!((-90.0..=90.0).contains(&point.latitude));
                assert!((-180.0..=180.0).contains(&point.longitude));
            }
            Ok(None)
            | Err(
                SysGeoError::Timeout
                | SysGeoError::InvalidCoordinates
                | SysGeoError::PlatformFailure { .. },
            ) => {}
            Err(other) => panic!("unexpected granted detect result after prompt: {other:?}"),
        },
        PermissionStatus::Denied => {
            let follow_up = detect_with_timeout(Duration::from_millis(100)).await;
            assert!(
                matches!(
                    follow_up,
                    Err(SysGeoError::PermissionDenied | SysGeoError::Timeout) | Ok(None)
                ),
                "unexpected denied follow-up detect result: {follow_up:?}",
            );
        }
        PermissionStatus::Prompt | PermissionStatus::Unknown | PermissionStatus::Unsupported => {
            panic!("manual prompt proof should not end in {requested:?}")
        }
    }
}
