#![forbid(unsafe_op_in_unsafe_fn)]

use std::{
    ffi::{CString, c_char},
    panic,
    time::Duration,
};

use sys_geo::{
    GeoPoint, SysGeoError, detect, detect_with_timeout, permission_status, request_permission,
};

fn run_proof() -> String {
    let mut lines = Vec::with_capacity(5);

    match pollster::block_on(permission_status()) {
        Ok(status) => lines.push(format!("proof-permission={status:?}")),
        Err(error) => lines.push(format!("proof-permission-error={}", format_error(&error))),
    }

    match pollster::block_on(request_permission()) {
        Ok(status) => lines.push(format!("proof-request-permission={status:?}")),
        Err(error) => lines.push(format!(
            "proof-request-permission-error={}",
            format_error(&error)
        )),
    }

    lines.push(format_result("detect", pollster::block_on(detect())));
    lines.push(format_result(
        "timeout",
        pollster::block_on(detect_with_timeout(Duration::from_secs(5))),
    ));
    lines.push("proof-complete".to_owned());

    lines.join("\n")
}

fn format_result(label: &str, result: Result<Option<GeoPoint>, SysGeoError>) -> String {
    match result {
        Ok(Some(point)) => format!(
            "proof-{label}-ok latitude={} longitude={}",
            point.latitude, point.longitude
        ),
        Ok(None) => format!("proof-{label}-none"),
        Err(error) => format!("proof-{label}-error={}", format_error(&error)),
    }
}

fn format_error(error: &SysGeoError) -> String {
    match error {
        SysGeoError::BackendUnavailable(message) => format!("BackendUnavailable({message})"),
        SysGeoError::PermissionDenied => "PermissionDenied".to_owned(),
        SysGeoError::PermissionRequired => "PermissionRequired".to_owned(),
        SysGeoError::HostManagedPermission => "HostManagedPermission".to_owned(),
        SysGeoError::PlatformFailure { backend, message } => {
            format!("PlatformFailure({backend},{message})")
        }
        SysGeoError::InvalidCoordinates => "InvalidCoordinates".to_owned(),
        SysGeoError::Timeout => "Timeout".to_owned(),
    }
}

fn into_c_string_ptr(output: String) -> *mut c_char {
    CString::new(output)
        .expect("proof output must not contain interior NUL bytes")
        .into_raw()
}

#[expect(
    unsafe_code,
    reason = "The iOS simulator proof bridge must export a stable C ABI symbol."
)]
#[unsafe(no_mangle)]
pub extern "C" fn sys_geo_ios_proof_run() -> *mut c_char {
    match panic::catch_unwind(run_proof) {
        Ok(output) => into_c_string_ptr(output),
        Err(_) => into_c_string_ptr("proof-panic".to_owned()),
    }
}

#[expect(
    unsafe_code,
    reason = "The iOS simulator proof bridge frees a heap C string allocated by Rust."
)]
#[unsafe(no_mangle)]
pub extern "C" fn sys_geo_ios_proof_string_free(pointer: *mut c_char) {
    if pointer.is_null() {
        return;
    }

    // SAFETY: `pointer` originates from `CString::into_raw` in
    // `sys_geo_ios_proof_run`, and this function is the paired free path.
    unsafe {
        drop(CString::from_raw(pointer));
    }
}
