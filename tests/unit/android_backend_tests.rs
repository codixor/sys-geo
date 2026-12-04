use super::{MAX_CACHE_AGE_NANOS, cache_is_fresh};

#[test]
fn bounds_cache_age_using_monotonic_nanoseconds() {
    let now = MAX_CACHE_AGE_NANOS * 2;
    assert!(cache_is_fresh(now, now));
    assert!(cache_is_fresh(now - MAX_CACHE_AGE_NANOS, now));
    assert!(!cache_is_fresh(now - MAX_CACHE_AGE_NANOS - 1, now));
    assert!(!cache_is_fresh(now + 1, now));
    assert!(!cache_is_fresh(0, now));
    assert!(!cache_is_fresh(i64::MIN, i64::MAX));
}

#[cfg(windows)]
mod jvm {
    use super::super::*;
    use jni::{InitArgsBuilder, objects::JClassLoader};
    use std::{
        fs,
        future::Future,
        pin::Pin,
        process::Command,
        sync::{
            Arc, OnceLock,
            atomic::{AtomicBool, Ordering},
        },
        task::{Context, Wake},
    };

    fn vm() -> &'static JavaVM {
        static VM: OnceLock<JavaVM> = OnceLock::new();
        VM.get_or_init(|| {
            let out = tempfile::tempdir().unwrap();
            let javac = std::env::var_os("JAVA_HOME").map_or_else(
                || "javac".into(),
                |home| std::path::PathBuf::from(home).join("bin/javac.exe"),
            );
            let sources = fs::read_dir(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/android-jvm"),
            )
            .unwrap()
            .map(|entry| entry.unwrap().path());
            assert!(
                Command::new(javac)
                    .arg("-d")
                    .arg(out.path())
                    .args(sources)
                    .status()
                    .unwrap()
                    .success()
            );
            let vm = JavaVM::new(
                InitArgsBuilder::new()
                    .option("-Xcheck:jni")
                    .build()
                    .unwrap(),
            )
            .unwrap();
            vm.attach_current_thread(|env| {
                let loader = JClassLoader::get_system_class_loader(env)?;
                for name in [
                    "android/content/ContentResolver",
                    "android/content/pm/PackageManager",
                    "android/provider/Settings",
                    "android/provider/Settings$Secure",
                    "android/location/Location",
                    "android/os/Build",
                    "android/os/Build$VERSION",
                    "android/os/SystemClock",
                    "android/os/CancellationSignal",
                    "android/os/CancellationSignal$Revoked",
                    "android/os/CancellationSignal$Manager",
                ] {
                    let bytes = fs::read(out.path().join(format!("{name}.class"))).unwrap();
                    env.define_class(None::<&jni::strings::JNIStr>, &loader, &bytes)?;
                }
                Ok::<_, JniError>(())
            })
            .unwrap();
            vm
        })
    }

    fn with_manager(test: impl FnOnce(&mut Env<'_>, &JObject<'_>)) {
        vm().attach_current_thread(|env| {
            let manager = env.new_object(
                const { jni_str!("android/os/CancellationSignal$Manager") },
                jni_sig!("()V"),
                &[],
            )?;
            test(env, &manager);
            Ok::<_, JniError>(())
        })
        .unwrap();
    }

    // Use the sole fixture owning ndk-context to exercise both real detect paths.
    fn exercise_consent_changes(env: &mut Env<'_>, manager: &JObject<'_>) {
        for timeout in [None, Some(Duration::from_secs(2))] {
            for change in 0..=3 {
                // unchanged, switch off, revoke, downgrade
                for reading in 0..=2 {
                    // fresh, invalid, null
                    env.call_method(
                        manager,
                        jni_str!("configureRead"),
                        jni_sig!("(II)V"),
                        &[JValue::Int(change), JValue::Int(reading)],
                    )
                    .unwrap();
                    let result = pollster::block_on(detect(timeout));
                    if change == 0 {
                        match reading {
                            0 => assert!(matches!(result, Ok(Some(_)))),
                            1 => assert!(matches!(result, Err(SysGeoError::InvalidCoordinates))),
                            _ => {
                                assert!(matches!(result, Err(SysGeoError::PlatformFailure { .. })));
                            }
                        }
                        continue;
                    }
                    assert!(
                        matches!(
                            result,
                            Err(SysGeoError::PermissionDenied | SysGeoError::PermissionRequired)
                        ),
                        "{result:?}"
                    );
                    #[cfg(feature = "geo-ip-fallback")]
                    {
                        struct NoLookup;
                        impl crate::GeoIpLookup for NoLookup {
                            fn lookup_ip(
                                &self,
                                _: std::net::IpAddr,
                            ) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError>
                            {
                                panic!("access changed during acquisition")
                            }
                        }
                        assert!(matches!(
                            crate::apply_geo_ip_fallback(result, [192, 0, 2, 1].into(), &NoLookup),
                            Err(crate::GeoIpFallbackError::System(_))
                        ));
                    }
                }
            }
        }
        env.call_method(
            manager,
            jni_str!("configureRead"),
            jni_sig!("(II)V"),
            &[JValue::Int(0), JValue::Int(0)],
        )
        .unwrap();
    }

    struct WakeFlag(AtomicBool);

    impl Wake for WakeFlag {
        fn wake(self: Arc<Self>) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    #[ignore = "requires a desktop JDK"]
    fn android_jvm_host_keeps_global_context_and_manages_the_prompt() {
        struct ReleaseContext;
        impl Drop for ReleaseContext {
            fn drop(&mut self) {
                // SAFETY: the unique fixture host still owns the global reference.
                unsafe {
                    ndk_context::release_android_context();
                }
            }
        }

        // This is the only desktop fixture that initializes ndk-context. Its
        // host-owned global reference outlives every JNI frame opened below.
        with_manager(|env, manager| {
            let context = env.new_global_ref(manager).unwrap();
            // SAFETY: both handles are live, and this is the unique test host.
            unsafe {
                ndk_context::initialize_android_context(
                    vm().get_raw().cast(),
                    context.as_raw().cast(),
                );
            }
            let _release = ReleaseContext;
            exercise_consent_changes(env, manager);
            assert_eq!(
                pollster::block_on(permission_status()).unwrap(),
                PermissionStatus::Granted
            );
            assert_eq!(
                pollster::block_on(request_permission()).unwrap(),
                PermissionStatus::Granted
            );
            env.call_method(
                manager,
                jni_str!("removePackageGrant"),
                jni_sig!("()V"),
                &[],
            )
            .unwrap();
            assert_eq!(
                pollster::block_on(permission_status()).unwrap(),
                PermissionStatus::Unknown
            );
            assert!(matches!(
                pollster::block_on(request_permission()),
                Err(SysGeoError::HostManagedPermission)
            ));
            assert!(env.is_same_object(manager, &context).unwrap());
        });
    }

    #[test]
    #[ignore = "requires a desktop JDK"]
    fn android_jvm_callback_wakes_pending_receiver() {
        with_manager(|env, manager| {
            let mut request = start_current_location(env, manager, "gps").unwrap();
            let flag = Arc::new(WakeFlag(AtomicBool::new(false)));
            let waker = Arc::clone(&flag).into();
            let mut cx = Context::from_waker(&waker);
            assert!(Pin::new(&mut request.result).poll(&mut cx).is_pending());
            env.call_method(manager, jni_str!("deliver"), jni_sig!("()V"), &[])
                .unwrap();
            assert!(flag.0.load(Ordering::SeqCst));
            let fix = request
                .result
                .try_recv()
                .unwrap()
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(fix.as_tuple(), (1.0, 2.0));
        });
    }

    #[test]
    #[ignore = "requires a desktop JDK"]
    fn android_jvm_drop_cancels_and_ignores_late_callback() {
        with_manager(|env, manager| {
            let request = start_current_location(env, manager, "gps").unwrap();
            drop(request);
            assert!(
                env.call_method(manager, jni_str!("isCanceled"), jni_sig!("()Z"), &[])
                    .unwrap()
                    .z()
                    .unwrap()
            );
            env.call_method(manager, jni_str!("deliver"), jni_sig!("()V"), &[])
                .unwrap();
            assert!(!env.exception_check());
        });
    }

    #[test]
    #[ignore = "requires a desktop JDK"]
    fn android_jvm_security_exception_after_grant_stops_probe_and_registration() {
        with_manager(|env, manager| {
            assert!(provider_enabled(env, manager, "gps", true).unwrap());
            env.call_method(manager, jni_str!("revoke"), jni_sig!("()V"), &[])
                .unwrap();
            let error = provider_enabled(env, manager, "gps", true).unwrap_err();
            assert!(matches!(error.classify(env), SysGeoError::PermissionDenied));
            let error = start_current_location(env, manager, "gps").err().unwrap();
            assert!(matches!(error.classify(env), SysGeoError::PermissionDenied));
            assert!(!env.exception_check());
            assert!(
                env.call_method(manager, jni_str!("isCanceled"), jni_sig!("()Z"), &[])
                    .unwrap()
                    .z()
                    .unwrap()
            );

            let error = env
                .throw_new(
                    jni_str!("java/lang/IllegalStateException"),
                    jni_str!("ambiguous failure"),
                )
                .unwrap_err();
            assert!(matches!(
                classify_jni_error(env, error),
                SysGeoError::PlatformFailure { .. }
            ));
        });
    }

    #[test]
    #[ignore = "requires a desktop JDK"]
    fn android_jvm_null_replies_and_revoked_location_switch_stop_fallback() {
        for sdk in [27, 28] {
            for disable in [false, true] {
                with_manager(|env, context| {
                    if disable {
                        env.call_method(
                            context,
                            jni_str!("disableDuringRead"),
                            jni_sig!("()V"),
                            &[],
                        )
                        .unwrap();
                    }
                    let error = latest_last_known_location(env, context, sdk, false)
                        .unwrap_err()
                        .classify(env);
                    if disable {
                        assert!(matches!(error, SysGeoError::PermissionDenied));
                    } else {
                        assert!(matches!(error, SysGeoError::PlatformFailure { .. }));
                    }
                    #[cfg(feature = "geo-ip-fallback")]
                    {
                        struct UnexpectedLookup;
                        impl crate::GeoIpLookup for UnexpectedLookup {
                            fn lookup_ip(
                                &self,
                                _: std::net::IpAddr,
                            ) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError>
                            {
                                panic!("Android refused or ambiguous read reached the IP resolver")
                            }
                        }
                        assert!(matches!(
                            crate::apply_geo_ip_fallback(
                                Err(error),
                                [192, 0, 2, 1].into(),
                                &UnexpectedLookup
                            ),
                            Err(crate::GeoIpFallbackError::System(_))
                        ));
                    }
                });
            }
        }
    }

    #[test]
    #[ignore = "requires a desktop JDK"]
    fn android_jvm_later_null_cannot_borrow_consent_from_a_stale_fix() {
        with_manager(|env, context| {
            env.call_method(context, jni_str!("staleThenNull"), jni_sig!("()V"), &[])
                .unwrap();
            let error = latest_last_known_location(env, context, 28, false).unwrap_err();
            assert!(matches!(
                error.classify(env),
                SysGeoError::PlatformFailure { .. }
            ));
            env.call_method(context, jni_str!("staleOnly"), jni_sig!("()V"), &[])
                .unwrap();
            assert!(
                latest_last_known_location(env, context, 28, false)
                    .unwrap()
                    .is_none()
            );
        });
    }
}
