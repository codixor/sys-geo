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

    validate_geo_point(latitude, longitude).map(Some)
}

pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::{PermissionDescriptor, PermissionName, PermissionState};

    let navigator = navigator()?;
    let permissions = match navigator.permissions() {
        Ok(permissions) => permissions,
        Err(_) => return Ok(PermissionStatus::Prompt),
    };

    let descriptor = PermissionDescriptor::new(PermissionName::Geolocation);
    let query = match permissions.query(descriptor.unchecked_ref::<js_sys::Object>()) {
        Ok(query) => query,
        Err(_) => return Ok(PermissionStatus::Prompt),
    };

    let status = match JsFuture::from(query).await {
        Ok(status) => status,
        Err(_) => return Ok(PermissionStatus::Prompt),
    };

    let status = status
        .dyn_into::<web_sys::PermissionStatus>()
        .map_err(|err: JsValue| SysGeoError::platform_failure("web", js_error_message(&err)))?;

    Ok(match status.state() {
        PermissionState::Granted => PermissionStatus::Granted,
        PermissionState::Denied => PermissionStatus::Denied,
        PermissionState::Prompt => PermissionStatus::Prompt,
        _ => PermissionStatus::Prompt,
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
            Ok(_) => Err(original),
            Err(_) => Err(original),
        },
        Err(other) => Err(other),
    }
}

async fn request_position(timeout: Option<Duration>) -> Result<wasm_bindgen::JsValue, SysGeoError> {
    use js_sys::{Function, Promise};
    use wasm_bindgen::{JsCast, JsValue, closure::Closure};
    use wasm_bindgen_futures::JsFuture;
    use web_sys::PositionOptions;

    let geolocation = navigator().and_then(|navigator| {
        navigator
            .geolocation()
            .map_err(|err| SysGeoError::platform_failure("web", js_error_message(&err)))
    })?;

    let mut options = PositionOptions::new();
    options.set_enable_high_accuracy(true);
    options.set_maximum_age(0);
    if let Some(timeout) = timeout {
        options.set_timeout(duration_to_timeout_ms(timeout));
    }

    let promise = Promise::new(&mut move |resolve: Function, reject: Function| {
        let reject_immediate = reject.clone();
        let success = Closure::once(move |position: JsValue| {
            let _ = resolve.call1(&JsValue::NULL, &position);
        });
        let error = Closure::once(move |err: JsValue| {
            let _ = reject.call1(&JsValue::NULL, &err);
        });

        let result = geolocation.get_current_position_with_error_callback_and_options(
            success.as_ref().unchecked_ref(),
            Some(error.as_ref().unchecked_ref()),
            &options,
        );
        if let Err(err) = result {
            let _ = reject_immediate.call1(&JsValue::NULL, &err);
        }

        success.forget();
        error.forget();
    });

    JsFuture::from(promise).await.map_err(map_geolocation_error)
}

fn navigator() -> Result<web_sys::Navigator, SysGeoError> {
    let window = web_sys::window().ok_or(SysGeoError::BackendUnavailable(
        "browser window is not available on this wasm target",
    ))?;
    Ok(window.navigator())
}

fn map_geolocation_error(err: wasm_bindgen::JsValue) -> SysGeoError {
    match reflect_u16(&err, "code") {
        Some(1) => SysGeoError::PermissionDenied,
        Some(3) => SysGeoError::Timeout,
        _ => {
            let message = reflect_string(&err, "message").unwrap_or_else(|| js_error_message(&err));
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

fn validate_geo_point(latitude: f64, longitude: f64) -> Result<GeoPoint, SysGeoError> {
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

fn duration_to_timeout_ms(timeout: Duration) -> u32 {
    timeout.as_millis().min(u128::from(u32::MAX)) as u32
}

fn reflect_f64(value: &wasm_bindgen::JsValue, key: &str) -> Option<f64> {
    use js_sys::Reflect;
    use wasm_bindgen::JsValue;

    Reflect::get(value, &JsValue::from_str(key)).ok()?.as_f64()
}

fn reflect_u16(value: &wasm_bindgen::JsValue, key: &str) -> Option<u16> {
    reflect_f64(value, key).map(|number| number as u16)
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
