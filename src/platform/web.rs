use crate::{GeoPoint, PermissionStatus, SysGeoError};
use std::time::Duration;

pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    use js_sys::Reflect;
    use wasm_bindgen::JsValue;

    let position = request_position(timeout).await?;

    let coords = Reflect::get(&position, &JsValue::from_str("coords"))
        .map_err(|err| SysGeoError::platform_failure("web", js_error_message(&err)))?;
    let latitude = reflect_f64(&coords, "latitude")
        .ok_or_else(|| SysGeoError::platform_failure("web", "missing latitude in position"))?;
    let longitude = reflect_f64(&coords, "longitude")
        .ok_or_else(|| SysGeoError::platform_failure("web", "missing longitude in position"))?;

    GeoPoint {
        latitude,
        longitude,
    }
    .validated()
    .map(Some)
}

pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{PermissionDescriptor, PermissionName, PermissionState};

    let navigator = navigator()?;
    let Ok(permissions) = navigator.permissions() else {
        return Ok(PermissionStatus::Unknown);
    };

    let descriptor = PermissionDescriptor::new(PermissionName::Geolocation);
    let Ok(query) = permissions.query(descriptor.unchecked_ref::<js_sys::Object>()) else {
        return Ok(PermissionStatus::Unknown);
    };

    let Ok(status) = JsFuture::from(query).await else {
        return Ok(PermissionStatus::Unknown);
    };

    let status = status
        .dyn_into::<web_sys::PermissionStatus>()
        .map_err(|err: JsValue| SysGeoError::platform_failure("web", js_error_message(&err)))?;

    Ok(match status.state() {
        PermissionState::Granted => PermissionStatus::Granted,
        PermissionState::Denied => PermissionStatus::Denied,
        PermissionState::Prompt => PermissionStatus::Prompt,
        _ => PermissionStatus::Unknown,
    })
}

pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    match request_position(None).await {
        Ok(_) => Ok(PermissionStatus::Granted),
        Err(SysGeoError::PermissionDenied) => Ok(PermissionStatus::Denied),
        Err(
            original @ (SysGeoError::Timeout
            | SysGeoError::InvalidCoordinates
            | SysGeoError::PlatformFailure { .. }),
        ) => match permission_status().await {
            Ok(granted_or_denied @ (PermissionStatus::Granted | PermissionStatus::Denied)) => {
                Ok(granted_or_denied)
            }
            _ => Err(original),
        },
        Err(other) => Err(other),
    }
}

async fn request_position(timeout: Option<Duration>) -> Result<wasm_bindgen::JsValue, SysGeoError> {
    use js_sys::Promise;
    use wasm_bindgen::JsValue;
    use wasm_bindgen_futures::JsFuture;
    use web_sys::PositionOptions;

    let geolocation = navigator()?
        .geolocation()
        .map_err(|err| map_geolocation_error(&err))?;
    let options = PositionOptions::new();
    options.set_enable_high_accuracy(true);
    options.set_maximum_age(0);
    if let Some(timeout) = timeout {
        options.set_timeout(duration_to_timeout_ms(timeout));
    }

    // The browser retains ordinary JS promise functions. Even a late callback
    // after clearWatch cannot call a Rust closure that has already been freed.
    let mut watch = None;
    let promise = Promise::new(&mut |resolve, reject| match geolocation
        .watch_position_with_error_callback_and_options(&resolve, Some(&reject), &options)
    {
        Ok(id) => {
            watch = Some(PositionWatch {
                provider: &geolocation,
                id,
                settle: resolve,
            });
        }
        Err(err) => {
            let _ = reject.call1(&JsValue::UNDEFINED, &err);
        }
    });
    let result = JsFuture::from(promise)
        .await
        .map_err(|err| map_geolocation_error(&err));
    drop(watch);
    result
}

struct PositionWatch<'a> {
    provider: &'a web_sys::Geolocation,
    id: i32,
    settle: js_sys::Function,
}

impl Drop for PositionWatch<'_> {
    fn drop(&mut self) {
        self.provider.clear_watch(self.id);
        // On cancellation also release the pending JsFuture's promise reactions.
        let _ = self.settle.call0(&wasm_bindgen::JsValue::UNDEFINED);
    }
}

fn navigator() -> Result<web_sys::Navigator, SysGeoError> {
    let window = web_sys::window().ok_or(SysGeoError::BackendUnavailable(
        "browser window is not available on this wasm target",
    ))?;
    Ok(window.navigator())
}

fn map_geolocation_error(err: &wasm_bindgen::JsValue) -> SysGeoError {
    if matches!(
        reflect_string(err, "name").as_deref(),
        Some("SecurityError" | "NotAllowedError")
    ) {
        return SysGeoError::PermissionDenied;
    }
    match reflect_f64(err, "code") {
        Some(1.0) => SysGeoError::PermissionDenied,
        Some(3.0) => SysGeoError::Timeout,
        _ => {
            let message = reflect_string(err, "message").unwrap_or_else(|| js_error_message(err));
            let lower = message.to_ascii_lowercase();
            if lower.contains("secure context") || lower.contains("secure origins") {
                SysGeoError::platform_failure(
                    "web",
                    "browser geolocation requires a secure context",
                )
            } else if lower.contains("denied") {
                SysGeoError::PermissionDenied
            } else {
                SysGeoError::platform_failure("web", message)
            }
        }
    }
}

fn duration_to_timeout_ms(timeout: Duration) -> u32 {
    u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX)
}

fn reflect_f64(value: &wasm_bindgen::JsValue, key: &str) -> Option<f64> {
    use js_sys::Reflect;
    use wasm_bindgen::JsValue;

    Reflect::get(value, &JsValue::from_str(key)).ok()?.as_f64()
}

fn reflect_string(value: &wasm_bindgen::JsValue, key: &str) -> Option<String> {
    use js_sys::Reflect;
    use wasm_bindgen::JsValue;

    Reflect::get(value, &JsValue::from_str(key))
        .ok()?
        .as_string()
}

fn js_error_message(value: &wasm_bindgen::JsValue) -> String {
    value.as_string().unwrap_or_else(|| format!("{value:?}"))
}
