#![allow(unsafe_code)]

use crate::{GeoPoint, PermissionStatus, SysGeoError};
use futures_channel::oneshot;
use jni::{
    Env, JavaVM,
    errors::Error as JniError,
    jni_sig, jni_str,
    objects::{JObject, JValue},
    refs::{Global, LoaderContext},
    sys::jobject,
};
use jni_min_helper::DynamicProxy;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Mutex,
    time::Duration,
};

const ANDROID_BACKEND: &str = "android";
const CURRENT_LOCATION_MIN_API: i32 = 30;
const MAX_CACHE_AGE_NANOS: i64 = 5 * 60 * 1_000_000_000;
const PROVIDERS: [&str; 4] = ["fused", "gps", "network", "passive"];
const ACCESS_FINE_LOCATION: &str = "android.permission.ACCESS_FINE_LOCATION";
const ACCESS_COARSE_LOCATION: &str = "android.permission.ACCESS_COARSE_LOCATION";

// Keep the JNI exception intact until it can be classified in its JNI frame.
#[derive(thiserror::Error, Debug)]
enum AndroidError {
    #[error(transparent)]
    Jni(#[from] JniError),
    #[error(transparent)]
    Geo(#[from] SysGeoError),
}

impl AndroidError {
    fn classify(self, env: &mut Env<'_>) -> SysGeoError {
        match self {
            Self::Geo(error) => error,
            Self::Jni(error) => classify_jni_error(env, error),
        }
    }
}

type AndroidResult<T> = Result<T, AndroidError>;
type Fix = Result<Option<GeoPoint>, SysGeoError>;

pub(super) async fn detect(timeout: Option<Duration>) -> Fix {
    // Each JNI frame closes before an await. Only owned global references
    // survive while Android is acquiring the fix.
    let mut active_returned_null = false;
    if timeout.is_some()
        && let Some((mut request, fine, sdk)) = with_android_context(|env, context| {
            let fine = location_grant(env, context)?;
            let manager = location_manager(env, context)?;
            let sdk = sdk_int(env)?;
            require_location_enabled(env, context, &manager, sdk)?;
            if sdk >= CURRENT_LOCATION_MIN_API {
                for name in PROVIDERS {
                    if name != "passive" && provider_enabled(env, &manager, name, fine)? {
                        return start_current_location(env, &manager, name)
                            .map(|r| Some((r, fine, sdk)));
                    }
                }
            }
            Ok(None)
        })?
    {
        let result = (&mut request.result)
            .await
            .map_err(|e| SysGeoError::platform_failure(ANDROID_BACKEND, e))?;
        request.cancel = None;
        // Consent can change while the callback is queued. An unavailable
        // context during this recheck must never authorize IP fallback.
        let result = with_android_context(|env, context| {
            let manager = location_manager(env, context)?;
            finish_read(
                env,
                context,
                &manager,
                sdk,
                fine,
                result.map_err(AndroidError::Geo),
            )
        })
        .map_err(|error| match error {
            SysGeoError::BackendUnavailable(reason) => {
                SysGeoError::platform_failure(ANDROID_BACKEND, reason)
            }
            other => other,
        })?;
        if let Some(point) = result {
            return Ok(Some(point));
        }
        active_returned_null = true;
    }
    with_android_context(|env, context| {
        let sdk = sdk_int(env)?;
        latest_last_known_location(env, context, sdk, active_returned_null)
    })
}

#[expect(clippy::unused_async, reason = "uniform platform API")]
pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    with_android_context(|env, context| {
        Ok(
            if has_permission(env, context, ACCESS_FINE_LOCATION)?
                || has_permission(env, context, ACCESS_COARSE_LOCATION)?
            {
                PermissionStatus::Granted
            } else {
                // PackageManager cannot tell whether the Activity can still prompt.
                PermissionStatus::Unknown
            },
        )
    })
}

pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    match permission_status().await? {
        PermissionStatus::Granted => Ok(PermissionStatus::Granted),
        _ => Err(SysGeoError::HostManagedPermission),
    }
}

fn with_android_context<T>(
    f: impl FnOnce(&mut Env<'_>, &JObject<'_>) -> AndroidResult<T>,
) -> Result<T, SysGeoError> {
    let context = catch_unwind(AssertUnwindSafe(ndk_context::android_context)).map_err(|_| {
        SysGeoError::BackendUnavailable("Android runtime context is not initialized")
    })?;
    let raw: jobject = context.context().cast();
    if raw.is_null() || context.vm().is_null() {
        return Err(SysGeoError::BackendUnavailable(
            "Android runtime context is missing",
        ));
    }
    // SAFETY: ndk-context stores the host VM for this Android runtime.
    let vm = unsafe { JavaVM::from_raw(context.vm().cast()) };
    vm.attach_current_thread(|env| -> Result<_, JniError> {
        let result = (|| {
            // SAFETY: the host owns a live global Context reference. The cast
            // borrows the handle only long enough to create our own local ref.
            let borrowed = unsafe { env.as_cast_raw::<JObject>(&raw)? };
            let context = env.new_local_ref(&*borrowed)?;
            f(env, &context)
        })();
        Ok(result.map_err(|error| error.classify(env)))
    })
    .map_err(|error| SysGeoError::platform_failure(ANDROID_BACKEND, error))?
}

fn classify_jni_error(env: &mut Env<'_>, error: JniError) -> SysGeoError {
    // SecurityException has subclasses (e.g. RecoverableSecurityException).
    // Clear only after retaining the throwable so IsInstanceOf is legal.
    let throwable = env.exception_occurred();
    let exception: Option<&JObject<'_>> = if let Some(ref throwable) = throwable {
        env.exception_clear();
        Some(throwable.as_ref())
    } else if let JniError::CaughtJavaException { ref exception, .. } = error {
        Some(exception.as_obj())
    } else {
        None
    };
    if let Some(exception) = exception
        && !exception.is_null()
    {
        match env.is_instance_of(exception, jni_str!("java/lang/SecurityException")) {
            Ok(true) => return SysGeoError::PermissionDenied,
            Ok(false) => {}
            Err(_) => env.exception_clear(),
        }
    }
    SysGeoError::platform_failure(ANDROID_BACKEND, error)
}

fn location_grant(env: &mut Env<'_>, context: &JObject<'_>) -> AndroidResult<bool> {
    let fine = has_permission(env, context, ACCESS_FINE_LOCATION)?;
    if !fine && !has_permission(env, context, ACCESS_COARSE_LOCATION)? {
        return Err(SysGeoError::PermissionRequired.into());
    }
    Ok(fine)
}

fn has_permission(env: &mut Env<'_>, context: &JObject<'_>, name: &str) -> AndroidResult<bool> {
    let package_manager = env
        .call_method(
            context,
            jni_str!("getPackageManager"),
            jni_sig!("()Landroid/content/pm/PackageManager;"),
            &[],
        )?
        .l()?;
    let package_name = env
        .call_method(
            context,
            jni_str!("getPackageName"),
            jni_sig!("()Ljava/lang/String;"),
            &[],
        )?
        .l()?;
    let permission = env.new_string(name)?;
    let result = env
        .call_method(
            &package_manager,
            jni_str!("checkPermission"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)I"),
            &[JValue::Object(&permission), JValue::Object(&package_name)],
        )?
        .i()?;
    Ok(result == 0) // PackageManager.PERMISSION_GRANTED
}

fn sdk_int(env: &mut Env<'_>) -> AndroidResult<i32> {
    Ok(env
        .get_static_field(
            jni_str!("android/os/Build$VERSION"),
            jni_str!("SDK_INT"),
            jni_sig!("I"),
        )?
        .i()?)
}

fn location_manager<'local>(
    env: &mut Env<'local>,
    context: &JObject<'_>,
) -> AndroidResult<JObject<'local>> {
    let name = env.new_string("location")?;
    let manager = env
        .call_method(
            context,
            jni_str!("getSystemService"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
            &[JValue::Object(&name)],
        )?
        .l()?;
    if manager.is_null() {
        return Err(
            SysGeoError::BackendUnavailable("Android location service is unavailable").into(),
        );
    }
    Ok(manager)
}

fn require_location_enabled(
    env: &mut Env<'_>,
    context: &JObject<'_>,
    manager: &JObject<'_>,
    sdk: i32,
) -> AndroidResult<()> {
    let enabled = if sdk >= 28 {
        env.call_method(manager, jni_str!("isLocationEnabled"), jni_sig!("()Z"), &[])?
            .z()?
    } else {
        let resolver = env
            .call_method(
                context,
                jni_str!("getContentResolver"),
                jni_sig!("()Landroid/content/ContentResolver;"),
                &[],
            )?
            .l()?;
        let setting = env.new_string("location_mode")?;
        // The overload without a default propagates a missing/invalid setting
        // as an ambiguous failure. LOCATION_MODE_OFF is zero.
        env.call_static_method(
            jni_str!("android/provider/Settings$Secure"),
            jni_str!("getInt"),
            jni_sig!("(Landroid/content/ContentResolver;Ljava/lang/String;)I"),
            &[JValue::Object(&resolver), JValue::Object(&setting)],
        )?
        .i()?
            != 0
    };
    if !enabled {
        return Err(SysGeoError::PermissionDenied.into());
    }
    Ok(())
}

fn provider_enabled(
    env: &mut Env<'_>,
    manager: &JObject<'_>,
    name: &str,
    fine: bool,
) -> AndroidResult<bool> {
    if name == "gps" && !fine {
        return Ok(false);
    }
    let name = env.new_string(name)?;
    Ok(env
        .call_method(
            manager,
            jni_str!("isProviderEnabled"),
            jni_sig!("(Ljava/lang/String;)Z"),
            &[JValue::Object(&name)],
        )?
        .z()?)
}

struct CurrentLocation {
    result: oneshot::Receiver<Fix>,
    cancel: Option<Global<JObject<'static>>>,
    vm: JavaVM,
    consumer: DynamicProxy,
}

impl Drop for CurrentLocation {
    fn drop(&mut self) {
        if let Some(signal) = self.cancel.take() {
            let _ = self.vm.attach_current_thread(|env| {
                env.call_method(&signal, jni_str!("cancel"), jni_sig!("()V"), &[])?;
                Ok::<_, JniError>(())
            });
        }
    }
}

fn start_current_location(
    env: &mut Env<'_>,
    manager: &JObject<'_>,
    provider: &str,
) -> AndroidResult<CurrentLocation> {
    let (consumer, result) = location_consumer(env)?;
    // Callback delivery does not require the caller's main Looper to be running.
    let executor = env
        .call_static_method(
            jni_str!("java/util/concurrent/ForkJoinPool"),
            jni_str!("commonPool"),
            jni_sig!("()Ljava/util/concurrent/ForkJoinPool;"),
            &[],
        )?
        .l()?;
    let signal = env.new_object(
        const { jni_str!("android/os/CancellationSignal") },
        jni_sig!("()V"),
        &[],
    )?;
    let provider = env.new_string(provider)?;
    let request = CurrentLocation {
        result,
        cancel: Some(env.new_global_ref(&signal)?),
        vm: env.get_java_vm()?,
        consumer,
    };
    env.call_method(
        manager,
        jni_str!("getCurrentLocation"),
        jni_sig!("(Ljava/lang/String;Landroid/os/CancellationSignal;Ljava/util/concurrent/Executor;Ljava/util/function/Consumer;)V"),
        &[
            JValue::Object(&provider),
            JValue::Object(&signal),
            JValue::Object(&executor),
            JValue::Object(&request.consumer),
        ],
    )
    // Classify and clear a registration exception before the guard cancels.
    .map_err(|error| classify_jni_error(env, error))?;
    Ok(request)
}

fn location_consumer(env: &mut Env<'_>) -> AndroidResult<(DynamicProxy, oneshot::Receiver<Fix>)> {
    // The proxy library checks then loads its Java bindings on first use.
    // Two concurrent first requests must not define its handler class twice.
    static BUILD_PROXY: Mutex<()> = Mutex::new(());
    let _building = BUILD_PROXY
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (sender, result) = oneshot::channel();
    let sender = Mutex::new(Some(sender));
    let consumer = DynamicProxy::build(
        env,
        &LoaderContext::None,
        [jni_str!("java/util/function/Consumer")],
        move |env, _, args| {
            let sender = sender
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            if let Some(sender) = sender {
                let result = (|| {
                    let location = args.get_element(env, 0)?;
                    if location.is_null() {
                        Ok(None)
                    } else {
                        point_from_location(env, &location).map(Some)
                    }
                })();
                let _ = sender.send(result.map_err(|error: AndroidError| error.classify(env)));
            }
            Ok(JObject::null())
        },
    )?;
    Ok((consumer, result))
}

fn latest_last_known_location(
    env: &mut Env<'_>,
    context: &JObject<'_>,
    sdk: i32,
    active_returned_null: bool,
) -> AndroidResult<Option<GeoPoint>> {
    let fine = location_grant(env, context)?;
    let manager = location_manager(env, context)?;
    require_location_enabled(env, context, &manager, sdk)?;
    let result = read_cache(env, &manager, sdk, fine, active_returned_null);
    finish_read(env, context, &manager, sdk, fine, result)
}

// Check both successful reads and invalid coordinates before the caller can
// expose a point or consult an IP resolver. Preserve terminal provider errors.
fn finish_read(
    env: &mut Env<'_>,
    context: &JObject<'_>,
    manager: &JObject<'_>,
    sdk: i32,
    started_fine: bool,
    result: AndroidResult<Option<GeoPoint>>,
) -> AndroidResult<Option<GeoPoint>> {
    if matches!(
        result,
        Ok(_)
            | Err(AndroidError::Geo(
                SysGeoError::InvalidCoordinates | SysGeoError::PlatformFailure { .. }
            ))
    ) {
        let fine = location_grant(env, context)?;
        if started_fine && !fine {
            return Err(SysGeoError::PermissionDenied.into());
        }
        require_location_enabled(env, context, manager, sdk)?;
    }
    result
}

fn read_cache(
    env: &mut Env<'_>,
    manager: &JObject<'_>,
    sdk: i32,
    fine: bool,
    active_returned_null: bool,
) -> AndroidResult<Option<GeoPoint>> {
    let mut newest_fix = None;
    let mut last_reply_null = active_returned_null;
    for name in PROVIDERS {
        // Android 10 and earlier require fine access for the passive provider.
        if name == "passive" && !fine && sdk < 30 {
            continue;
        }
        if !provider_enabled(env, manager, name, fine)? {
            continue;
        }
        let provider = env.new_string(name)?;
        let location = env
            .call_method(
                manager,
                jni_str!("getLastKnownLocation"),
                jni_sig!("(Ljava/lang/String;)Landroid/location/Location;"),
                &[JValue::Object(&provider)],
            )?
            .l()?;
        last_reply_null = location.is_null();
        if last_reply_null {
            continue;
        }
        let timestamp = env
            .call_method(
                &location,
                jni_str!("getElapsedRealtimeNanos"),
                jni_sig!("()J"),
                &[],
            )?
            .j()?;
        let now = env
            .call_static_method(
                jni_str!("android/os/SystemClock"),
                jni_str!("elapsedRealtimeNanos"),
                jni_sig!("()J"),
                &[],
            )?
            .j()?;
        if cache_is_fresh(timestamp, now)
            && newest_fix
                .as_ref()
                .is_none_or(|(best, _)| timestamp > *best)
        {
            newest_fix = Some((timestamp, point_from_location(env, &location)?));
        }
    }
    if let Some((_, point)) = newest_fix {
        return Ok(Some(point));
    }
    if last_reply_null {
        // AppOps can silently reject a location read even when both the runtime
        // permission and global switch are enabled. Null alone is inconclusive.
        return Err(SysGeoError::platform_failure(
            ANDROID_BACKEND,
            "no location returned; access for this operation could not be verified",
        )
        .into());
    }
    Ok(None)
}

fn cache_is_fresh(timestamp: i64, now: i64) -> bool {
    timestamp > 0 && timestamp <= now && now - timestamp <= MAX_CACHE_AGE_NANOS
}

fn point_from_location(env: &mut Env<'_>, location: &JObject<'_>) -> AndroidResult<GeoPoint> {
    let latitude = env
        .call_method(location, jni_str!("getLatitude"), jni_sig!("()D"), &[])?
        .d()?;
    let longitude = env
        .call_method(location, jni_str!("getLongitude"), jni_sig!("()D"), &[])?
        .d()?;
    Ok(GeoPoint {
        latitude,
        longitude,
    }
    .validated()?)
}

#[cfg(test)]
#[path = "../../tests/unit/android_backend_tests.rs"]
mod tests;
