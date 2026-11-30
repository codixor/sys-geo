#![cfg_attr(target_os = "android", no_main)]

#[cfg(target_os = "android")]
use android_activity::AndroidApp;
#[cfg(target_os = "android")]
use android_logger::Config;
#[cfg(target_os = "android")]
use log::{LevelFilter, error, info};
#[cfg(target_os = "android")]
use std::{sync::OnceLock, time::Duration};
#[cfg(target_os = "android")]
use sys_geo::{
    GeoPoint, PermissionStatus, SysGeoError, detect, detect_with_timeout, permission_status,
    request_permission,
};

#[cfg(not(target_os = "android"))]
#[allow(dead_code)]
fn main() {}

#[cfg(target_os = "android")]
static LOGGER: OnceLock<()> = OnceLock::new();

#[cfg(target_os = "android")]
fn init_logger() {
    LOGGER.get_or_init(|| {
        android_logger::init_once(
            Config::default()
                .with_tag("sys-geo-proof")
                .with_max_level(LevelFilter::Info),
        );
    });
}

#[cfg(target_os = "android")]
fn log_detect_result(label: &str, result: Result<Option<GeoPoint>, SysGeoError>) {
    match result {
        Ok(Some(point)) => info!(
            "proof-{label}-ok latitude={} longitude={}",
            point.latitude, point.longitude
        ),
        Ok(None) => info!("proof-{label}-none"),
        Err(error) => info!("proof-{label}-error={}", format_error(&error)),
    }
}

#[cfg(target_os = "android")]
fn format_error(error: &SysGeoError) -> String {
    match error {
        SysGeoError::BackendUnavailable(message) => format!("BackendUnavailable({message})"),
        SysGeoError::PermissionDenied => "PermissionDenied".to_owned(),
        SysGeoError::HostManagedPermission => "HostManagedPermission".to_owned(),
        SysGeoError::PermissionRequired => "PermissionRequired".to_owned(),
        SysGeoError::PlatformFailure { backend, message } => {
            format!("PlatformFailure({backend},{message})")
        }
        SysGeoError::InvalidCoordinates => "InvalidCoordinates".to_owned(),
        SysGeoError::Timeout => "Timeout".to_owned(),
    }
}

#[cfg(target_os = "android")]
fn run_proof() {
    match pollster::block_on(permission_status()) {
        Ok(status) => {
            info!("proof-permission={status:?}");
            if matches!(
                status,
                PermissionStatus::Prompt | PermissionStatus::Denied | PermissionStatus::Unknown
            ) {
                info!("proof-permission-blocked={status:?}");
            }
        }
        Err(error) => {
            error!("proof-permission-error={}", format_error(&error));
        }
    }

    match pollster::block_on(request_permission()) {
        Ok(status) => {
            info!("proof-request-permission={status:?}");
            if matches!(
                status,
                PermissionStatus::Prompt | PermissionStatus::Denied | PermissionStatus::Unknown
            ) {
                info!("proof-request-permission-blocked={status:?}");
            }
        }
        Err(error) => {
            error!("proof-request-permission-error={}", format_error(&error));
        }
    }

    log_detect_result("detect", pollster::block_on(detect()));
    log_detect_result(
        "timeout",
        pollster::block_on(detect_with_timeout(Duration::from_secs(5))),
    );

    info!("proof-complete");
}

#[cfg(target_os = "android")]
#[expect(
    unsafe_code,
    reason = "Android NativeActivity entrypoint symbol is required by cargo-apk."
)]
#[expect(
    clippy::no_mangle_with_rust_abi,
    reason = "android-activity declares android_main with the Rust ABI and AndroidApp parameter."
)]
#[unsafe(no_mangle)]
fn android_main(_app: AndroidApp) {
    init_logger();
    info!("starting sys-geo Android proof");
    match std::panic::catch_unwind(run_proof) {
        Ok(()) => info!("sys-geo Android proof finished"),
        Err(_) => error!("sys-geo Android proof panicked"),
    }
}
