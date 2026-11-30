#![allow(unsafe_code)]

use crate::{GeoPoint, PermissionStatus, SysGeoError};
use jni::{
    JavaVM,
    errors::Error as JniError,
    jni_sig, jni_str,
    objects::{JClass, JObject, JValue},
    sys::jobject,
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    thread,
    time::Duration,
};

const ANDROID_BACKEND: &str = "android";
const ANDROID_CONTEXT_UNAVAILABLE: &str =
    "android system geolocation requires an initialized Android runtime context";
const ANDROID_LOCATION_SERVICE_UNAVAILABLE: &str =
    "android location service is not available on this device";
const ACCESS_FINE_LOCATION: &str = "ACCESS_FINE_LOCATION";
const ACCESS_COARSE_LOCATION: &str = "ACCESS_COARSE_LOCATION";
const ACTIVE_PROVIDER_POLL_INTERVAL: Duration = Duration::from_millis(50);
const CURRENT_LOCATION_MIN_API: i32 = 30;
const PROVIDERS: [&str; 4] = ["fused", "gps", "network", "passive"];
const ACTIVE_PROVIDERS: [&str; 3] = ["fused", "gps", "network"];

#[allow(clippy::unused_async)]
pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    with_android_context(|env, context| detect_inner(env, context, timeout))
}

#[allow(clippy::unused_async)]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    with_android_context(permission_status_inner)
}

#[allow(clippy::unused_async)]
pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    permission_status().await
}

fn with_android_context<T, F>(f: F) -> Result<T, SysGeoError>
where
    F: FnOnce(&mut jni::Env<'_>, &JObject<'_>) -> Result<T, SysGeoError>,
{
    let context = catch_unwind(AssertUnwindSafe(ndk_context::android_context))
        .map_err(|_| SysGeoError::BackendUnavailable(ANDROID_CONTEXT_UNAVAILABLE))?;

    // SAFETY: `ndk_context` stores the process JavaVM pointer for the active
    // Android runtime and guarantees it stays valid while the runtime is alive.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };

    vm.attach_current_thread(
        |env| -> Result<Result<T, SysGeoError>, jni::errors::Error> {
            // SAFETY: `ndk_context` exposes a live Android `Context` handle.
            // We only use this temporary wrapper to create a new local
            // reference inside the current JNI frame before handing it to the
            // rest of the backend.
            let raw_context = unsafe { JObject::from_raw(env, context.context() as jobject) };
            let local_context = env.new_local_ref(&raw_context)?;
            Ok(f(env, &local_context))
        },
    )
    .map_err(map_jni_error)?
}

fn detect_inner(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
    timeout: Option<Duration>,
) -> Result<Option<GeoPoint>, SysGeoError> {
    if !has_any_location_permission(env, context)? {
        return Err(SysGeoError::PermissionRequired);
    }

    let manager = location_manager(env, context)?;
    if let Some(timeout) = timeout {
        match current_location(env, context, &manager, timeout)? {
            ActiveLocationResult::Resolved(point) => return Ok(Some(point)),
            ActiveLocationResult::Unavailable => {}
        }
    }

    latest_last_known_location(env, &manager)
}

enum ActiveLocationResult {
    Resolved(GeoPoint),
    Unavailable,
}

fn permission_status_inner(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
) -> Result<PermissionStatus, SysGeoError> {
    if has_any_location_permission(env, context)? {
        Ok(PermissionStatus::Granted)
    } else {
        Ok(PermissionStatus::Prompt)
    }
}

fn has_any_location_permission(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
) -> Result<bool, SysGeoError> {
    Ok(has_permission(env, context, ACCESS_FINE_LOCATION)?
        || has_permission(env, context, ACCESS_COARSE_LOCATION)?)
}

fn has_permission(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
    permission_field: &str,
) -> Result<bool, SysGeoError> {
    let package_manager = env
        .call_method(
            context,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let package_name = env
        .call_method(
            context,
            jni_str!("getPackageName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let permission = match permission_field {
        ACCESS_FINE_LOCATION => env
            .get_static_field(
                jni_str!("android/Manifest$permission"),
                jni_str!("ACCESS_FINE_LOCATION"),
                jni_sig!("Ljava/lang/String;"),
            )
            .map_err(map_jni_error)?
            .l()
            .map_err(map_jni_error)?,
        ACCESS_COARSE_LOCATION => env
            .get_static_field(
                jni_str!("android/Manifest$permission"),
                jni_str!("ACCESS_COARSE_LOCATION"),
                jni_sig!("Ljava/lang/String;"),
            )
            .map_err(map_jni_error)?
            .l()
            .map_err(map_jni_error)?,
        _ => {
            return Err(SysGeoError::platform_failure(
                ANDROID_BACKEND,
                format!("unknown Android permission field: {permission_field}"),
            ));
        }
    };
    let granted = env
        .get_static_field(
            jni_str!("android/content/pm/PackageManager"),
            jni_str!("PERMISSION_GRANTED"),
            jni_sig!("I"),
        )
        .map_err(map_jni_error)?
        .i()
        .map_err(map_jni_error)?;

    let result = env
        .call_method(
            &package_manager,
            jni_str!("checkPermission"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
            &[JValue::Object(&permission), JValue::Object(&package_name)],
        )
        .map_err(map_jni_error)?
        .i()
        .map_err(map_jni_error)?;

    Ok(result == granted)
}

fn location_manager<'local>(
    env: &mut jni::Env<'local>,
    context: &JObject<'_>,
) -> Result<JObject<'local>, SysGeoError> {
    let service_name = env
        .get_static_field(
            jni_str!("android/content/Context"),
            jni_str!("LOCATION_SERVICE"),
            jni_sig!("Ljava/lang/String;"),
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let manager = env
        .call_method(
            context,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(&service_name)],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;

    if manager.is_null() {
        return Err(SysGeoError::BackendUnavailable(
            ANDROID_LOCATION_SERVICE_UNAVAILABLE,
        ));
    }

    Ok(manager)
}

fn current_location(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
    manager: &JObject<'_>,
    timeout: Duration,
) -> Result<ActiveLocationResult, SysGeoError> {
    if sdk_int(env)? < CURRENT_LOCATION_MIN_API {
        return Ok(ActiveLocationResult::Unavailable);
    }

    let Some(provider_name) = active_provider(env, context, manager)? else {
        return Ok(ActiveLocationResult::Unavailable);
    };
    let Some(consumer) = future_consumer(env)? else {
        return Ok(ActiveLocationResult::Unavailable);
    };
    let future = consumer.future;
    let cancellation_signal = env
        .new_object(
            const { jni_str!("android/os/CancellationSignal") },
            jni_sig!("()V"),
            &[],
        )
        .map_err(map_jni_error)?;
    let executor = env
        .call_method(
            context,
            jni_str!("getMainExecutor"),
            jni_sig!("()Ljava/util/concurrent/Executor;"),
            &[],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let provider = env.new_string(provider_name).map_err(map_jni_error)?;

    env.call_method(
        manager,
        jni_str!("getCurrentLocation"),
        jni_sig!(
            "(Ljava/lang/String;Landroid/os/CancellationSignal;Ljava/util/concurrent/Executor;Ljava/util/function/Consumer;)V"
        ),
        &[
            JValue::Object(&provider),
            JValue::Object(&cancellation_signal),
            JValue::Object(&executor),
            JValue::Object(&consumer.consumer),
        ],
    )
    .map_err(map_jni_error)?;

    let start = std::time::Instant::now();
    loop {
        let is_done = env
            .call_method(&future, jni_str!("isDone"), jni_sig!("()Z"), &[])
            .map_err(map_jni_error)?
            .z()
            .map_err(map_jni_error)?;
        if is_done {
            let location = env
                .call_method(
                    &future,
                    jni_str!("getNow"),
                    jni_sig!("(Ljava/lang/Object;)Ljava/lang/Object;"),
                    &[JValue::Object(&JObject::null())],
                )
                .map_err(map_jni_error)?
                .l()
                .map_err(map_jni_error)?;
            if location.is_null() {
                return Ok(ActiveLocationResult::Unavailable);
            }

            let point = point_from_location(env, &location)?;
            return Ok(ActiveLocationResult::Resolved(point));
        }

        if start.elapsed() >= timeout {
            env.call_method(
                &cancellation_signal,
                jni_str!("cancel"),
                jni_sig!("()V"),
                &[],
            )
            .map_err(map_jni_error)?;
            return Err(SysGeoError::Timeout);
        }

        thread::sleep(ACTIVE_PROVIDER_POLL_INTERVAL.min(timeout));
    }
}

struct CurrentLocationConsumer<'local> {
    future: JObject<'local>,
    consumer: JObject<'local>,
}

fn future_consumer<'local>(
    env: &mut jni::Env<'local>,
) -> Result<Option<CurrentLocationConsumer<'local>>, SysGeoError> {
    let future = env
        .new_object(
            const { jni_str!("java/util/concurrent/CompletableFuture") },
            jni_sig!("()V"),
            &[],
        )
        .map_err(map_jni_error)?;

    let Some(consumer_class) = optional_class_for_name(env, "java.util.function.Consumer")? else {
        return Ok(None);
    };
    let Some(method_handle_proxies) =
        optional_class_for_name(env, "java.lang.invoke.MethodHandleProxies")?
    else {
        return Ok(None);
    };
    let lookup = env
        .call_static_method(
            jni_str!("java/lang/invoke/MethodHandles"),
            jni_str!("publicLookup"),
            jni_sig!("()Ljava/lang/invoke/MethodHandles$Lookup;"),
            &[],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let future_class = env.get_object_class(&future).map_err(map_jni_error)?;
    let method_name = env.new_string("complete").map_err(map_jni_error)?;
    let method_type = complete_method_type(env)?;
    let method_handle = env
        .call_method(
            &lookup,
            jni_str!("findVirtual"),
            jni_sig!(
                "(Ljava/lang/Class;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/MethodHandle;"
            ),
            &[
                JValue::Object(future_class.as_ref()),
                JValue::Object(&method_name),
                JValue::Object(&method_type),
            ],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let bound_method_handle = env
        .call_method(
            &method_handle,
            jni_str!("bindTo"),
            jni_sig!("(Ljava/lang/Object;)Ljava/lang/invoke/MethodHandle;"),
            &[JValue::Object(&future)],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;
    let consumer_interface: &JObject<'_> = consumer_class.as_ref();
    let consumer = env
        .call_static_method(
            &method_handle_proxies,
            jni_str!("asInterfaceInstance"),
            jni_sig!("(Ljava/lang/Class;Ljava/lang/invoke/MethodHandle;)Ljava/lang/Object;"),
            &[
                JValue::Object(consumer_interface),
                JValue::Object(&bound_method_handle),
            ],
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;

    Ok(Some(CurrentLocationConsumer { future, consumer }))
}

fn complete_method_type<'local>(
    env: &mut jni::Env<'local>,
) -> Result<JObject<'local>, SysGeoError> {
    let class_class = env
        .find_class(const { jni_str!("java/lang/Class") })
        .map_err(map_jni_error)?;
    let params = env
        .new_object_array(1, &class_class, JObject::null())
        .map_err(map_jni_error)?;
    let object_class = env
        .find_class(const { jni_str!("java/lang/Object") })
        .map_err(map_jni_error)?;
    let object_class_object: &JObject<'_> = object_class.as_ref();
    params
        .set_element(env, 0, object_class_object)
        .map_err(map_jni_error)?;
    let boolean_type = env
        .get_static_field(
            jni_str!("java/lang/Boolean"),
            jni_str!("TYPE"),
            jni_sig!("Ljava/lang/Class;"),
        )
        .map_err(map_jni_error)?
        .l()
        .map_err(map_jni_error)?;

    env.call_static_method(
        jni_str!("java/lang/invoke/MethodType"),
        jni_str!("methodType"),
        jni_sig!("(Ljava/lang/Class;[Ljava/lang/Class;)Ljava/lang/invoke/MethodType;"),
        &[
            JValue::Object(&boolean_type),
            JValue::Object(params.as_ref()),
        ],
    )
    .map_err(map_jni_error)?
    .l()
    .map_err(map_jni_error)
}

fn optional_class_for_name<'local>(
    env: &mut jni::Env<'local>,
    class_name: &str,
) -> Result<Option<JClass<'local>>, SysGeoError> {
    let name = env.new_string(class_name).map_err(map_jni_error)?;
    let class = match JClass::for_name(env, &name) {
        Ok(class) => class,
        Err(JniError::JavaException) => {
            let _ = env.exception_catch();
            return Ok(None);
        }
        Err(error) => return Err(map_jni_error(error)),
    };

    Ok(Some(class))
}

fn sdk_int(env: &mut jni::Env<'_>) -> Result<i32, SysGeoError> {
    env.get_static_field(
        jni_str!("android/os/Build$VERSION"),
        jni_str!("SDK_INT"),
        jni_sig!("I"),
    )
    .map_err(map_jni_error)?
    .i()
    .map_err(map_jni_error)
}

fn active_provider(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
    manager: &JObject<'_>,
) -> Result<Option<&'static str>, SysGeoError> {
    let fine_permission = has_permission(env, context, ACCESS_FINE_LOCATION)?;
    let coarse_permission = has_permission(env, context, ACCESS_COARSE_LOCATION)?;

    for provider_name in ACTIVE_PROVIDERS {
        if provider_name == "fused" && !(fine_permission || coarse_permission) {
            continue;
        }
        if provider_name == "gps" && !fine_permission {
            continue;
        }
        if provider_name == "network" && !(fine_permission || coarse_permission) {
            continue;
        }
        if is_provider_enabled(env, manager, provider_name)? {
            return Ok(Some(provider_name));
        }
    }

    Ok(None)
}

fn is_provider_enabled(
    env: &mut jni::Env<'_>,
    manager: &JObject<'_>,
    provider_name: &str,
) -> Result<bool, SysGeoError> {
    let provider = env.new_string(provider_name).map_err(map_jni_error)?;
    match env.call_method(
        manager,
        jni_str!("isProviderEnabled"),
        jni_sig!("(Ljava/lang/String;)Z"),
        &[JValue::Object(&provider)],
    ) {
        Ok(value) => value.z().map_err(map_jni_error),
        Err(JniError::JavaException) => {
            let _ = env.exception_catch();
            Ok(false)
        }
        Err(error) => Err(map_jni_error(error)),
    }
}

fn latest_last_known_location(
    env: &mut jni::Env<'_>,
    manager: &JObject<'_>,
) -> Result<Option<GeoPoint>, SysGeoError> {
    let mut newest_fix = None;

    for provider_name in PROVIDERS {
        if !is_provider_enabled(env, manager, provider_name)? {
            continue;
        }

        let provider = env.new_string(provider_name).map_err(map_jni_error)?;
        let location = env
            .call_method(
                manager,
                jni_str!("getLastKnownLocation"),
                jni_sig!("(Ljava/lang/String;)Landroid/location/Location;"),
                &[JValue::Object(&provider)],
            )
            .map_err(map_jni_error)?
            .l()
            .map_err(map_jni_error)?;
        if location.is_null() {
            continue;
        }

        let point = point_from_location(env, &location)?;
        let timestamp = env
            .call_method(&location, jni_str!("getTime"), jni_sig!("()J"), &[])
            .map_err(map_jni_error)?
            .j()
            .map_err(map_jni_error)?;

        if newest_fix
            .as_ref()
            .is_none_or(|(best_timestamp, _)| timestamp > *best_timestamp)
        {
            newest_fix = Some((timestamp, point));
        }
    }

    Ok(newest_fix.map(|(_, point)| point))
}

fn point_from_location(
    env: &mut jni::Env<'_>,
    location: &JObject<'_>,
) -> Result<GeoPoint, SysGeoError> {
    let latitude = env
        .call_method(location, jni_str!("getLatitude"), jni_sig!("()D"), &[])
        .map_err(map_jni_error)?
        .d()
        .map_err(map_jni_error)?;
    let longitude = env
        .call_method(location, jni_str!("getLongitude"), jni_sig!("()D"), &[])
        .map_err(map_jni_error)?
        .d()
        .map_err(map_jni_error)?;

    checked_point(latitude, longitude)
}

fn checked_point(latitude: f64, longitude: f64) -> Result<GeoPoint, SysGeoError> {
    if !latitude.is_finite()
        || !longitude.is_finite()
        || !(-90.0..=90.0).contains(&latitude)
        || !(-180.0..=180.0).contains(&longitude)
    {
        return Err(SysGeoError::InvalidCoordinates);
    }

    Ok(GeoPoint {
        latitude,
        longitude,
    })
}

fn map_jni_error(error: jni::errors::Error) -> SysGeoError {
    SysGeoError::platform_failure(ANDROID_BACKEND, error)
}
