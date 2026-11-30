use sys_geo::test_support;

#[test]
fn geoclue_headless_or_server_sessions_skip_runtime_detection() {
    assert!(test_support::linux_should_skip_geoclue_runtime(
        test_support::LinuxDesktopEnvironment {
            explicit_skip: false,
            flatpak_runtime: false,
            graphical_session: false,
            session_bus_hint: false,
        }
    ));
}

#[test]
fn geoclue_desktop_does_not_require_a_session_bus() {
    assert!(!test_support::linux_should_skip_geoclue_runtime(
        test_support::LinuxDesktopEnvironment {
            explicit_skip: false,
            flatpak_runtime: false,
            graphical_session: true,
            session_bus_hint: false,
        }
    ));
}

#[test]
fn geoclue_flatpak_and_desktop_sessions_keep_runtime_detection_enabled() {
    assert!(!test_support::linux_should_skip_geoclue_runtime(
        test_support::LinuxDesktopEnvironment {
            explicit_skip: false,
            flatpak_runtime: false,
            graphical_session: true,
            session_bus_hint: true,
        }
    ));
    assert!(!test_support::linux_should_skip_geoclue_runtime(
        test_support::LinuxDesktopEnvironment {
            explicit_skip: false,
            flatpak_runtime: true,
            graphical_session: false,
            session_bus_hint: false,
        }
    ));
}

#[test]
fn geoclue_explicit_skip_override_wins() {
    assert!(test_support::linux_should_skip_geoclue_runtime(
        test_support::LinuxDesktopEnvironment {
            explicit_skip: true,
            flatpak_runtime: true,
            graphical_session: true,
            session_bus_hint: true,
        }
    ));
}
