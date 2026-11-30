use crate::{GeoPoint, PermissionStatus, SysGeoError};
use std::time::Duration;

// Exercise Android JNI ownership and exception translation against a synthetic
// host JVM in the Windows test job.
#[cfg(all(test, windows))]
#[allow(dead_code)]
mod android;

cfg_if::cfg_if! {
    if #[cfg(target_os = "windows")] {
        mod windows;
        use windows as imp;
    } else if #[cfg(any(
        target_os = "linux",
        target_os = "freebsd",
        target_os = "netbsd",
        target_os = "openbsd",
        target_os = "dragonfly",
    ))] {
        mod geoclue;
        use geoclue as imp;
    } else if #[cfg(any(target_os = "macos", target_os = "ios"))] {
        mod apple;
        use apple as imp;
    } else if #[cfg(target_os = "android")] {
        mod android;
        use android as imp;
    } else if #[cfg(target_arch = "wasm32")] {
        mod web;
        use web as imp;
    } else {
        mod unsupported;
        use unsupported as imp;
    }
}

pub(crate) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    imp::detect(timeout).await
}

pub(crate) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    imp::permission_status().await
}

pub(crate) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    imp::request_permission().await
}
