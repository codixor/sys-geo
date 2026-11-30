#![cfg(target_os = "linux")]

use std::{
    env,
    ffi::OsString,
    process::Command,
    sync::{Arc, Mutex},
};

use sys_geo::{GeoPoint, detect, permission_status};
use zbus::{OwnedObjectPath, connection::Builder, interface};

const GEOCLUE_SERVICE_NAME: &str = "org.freedesktop.GeoClue2";
const MANAGER_PATH: &str = "/org/freedesktop/GeoClue2/Manager";
const CLIENT_PATH: &str = "/org/freedesktop/GeoClue2/Client0";
const LOCATION_PATH: &str = "/org/freedesktop/GeoClue2/Location0";
const ROOT_PATH: &str = "/";

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn linux_geoclue_backend_roundtrip_matches_golden() {
    let _guard = ENV_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let bus = SessionBus::spawn();
    let _dbus_env = EnvVarGuard::set("DBUS_SESSION_BUS_ADDRESS", &bus.address);
    let _desktop = EnvVarGuard::set("DISPLAY", ":test");
    let _desktop_id = EnvVarGuard::set("SYS_GEO_DESKTOP_ID", "sys-geo-linux-docker");

    let state = Arc::new(Mutex::new(MockGeoClueState::default()));
    let _service = MockGeoClueService::serve(&bus.address, Arc::clone(&state));

    let permission =
        pollster::block_on(permission_status()).expect("permission_status should succeed");
    let point = pollster::block_on(detect())
        .expect("detect should succeed")
        .expect("detect should return a fix");

    let state = state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let actual = format!(
        "permission_status={permission:?}\n\
detect=({}, {})\n\
desktop_id={}\n\
requested_accuracy_level={}\n\
distance_threshold={}\n\
time_threshold={}\n\
started={}\n\
stopped={}\n\
deleted={}\n",
        point.latitude,
        point.longitude,
        state.desktop_id.as_deref().unwrap_or(""),
        state.requested_accuracy_level.unwrap_or_default(),
        state.distance_threshold.unwrap_or_default(),
        state.time_threshold.unwrap_or_default(),
        state.started,
        state.stopped,
        state.deleted,
    );

    assert_eq!(
        actual,
        include_str!("golden/linux_docker_geoclue.txt"),
        "linux GeoClue docker runtime contract drifted",
    );
}

#[derive(Debug, Default)]
struct MockGeoClueState {
    desktop_id: Option<String>,
    requested_accuracy_level: Option<u32>,
    distance_threshold: Option<u32>,
    time_threshold: Option<u32>,
    started: bool,
    stopped: bool,
    deleted: bool,
}

#[derive(Clone)]
struct MockGeoClueManager {
    state: Arc<Mutex<MockGeoClueState>>,
}

#[interface(name = "org.freedesktop.GeoClue2.Manager")]
impl MockGeoClueManager {
    #[allow(clippy::unused_self, reason = "D-Bus interface method")]
    fn get_client(&self) -> OwnedObjectPath {
        CLIENT_PATH.try_into().expect("valid client object path")
    }

    #[allow(clippy::needless_pass_by_value, reason = "owned D-Bus method argument")]
    fn delete_client(&self, client: OwnedObjectPath) {
        assert_eq!(client.as_str(), CLIENT_PATH);
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .deleted = true;
    }

    #[zbus(property)]
    #[allow(clippy::unused_self, reason = "D-Bus interface property")]
    fn available_accuracy_level(&self) -> u32 {
        8
    }
}

#[derive(Clone)]
struct MockGeoClueClient {
    state: Arc<Mutex<MockGeoClueState>>,
}

#[interface(name = "org.freedesktop.GeoClue2.Client")]
impl MockGeoClueClient {
    fn start(&self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .started = true;
    }

    fn stop(&self) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .stopped = true;
    }

    #[zbus(property)]
    fn location(&self) -> OwnedObjectPath {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.started {
            LOCATION_PATH
                .try_into()
                .expect("valid location object path")
        } else {
            ROOT_PATH.try_into().expect("valid root object path")
        }
    }

    #[zbus(property)]
    fn set_desktop_id(&self, desktop_id: &str) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .desktop_id = Some(desktop_id.to_owned());
    }

    #[zbus(property)]
    fn set_requested_accuracy_level(&self, accuracy_level: u32) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .requested_accuracy_level = Some(accuracy_level);
    }

    #[zbus(property)]
    fn set_distance_threshold(&self, distance_threshold: u32) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .distance_threshold = Some(distance_threshold);
    }

    #[zbus(property)]
    fn set_time_threshold(&self, time_threshold: u32) {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .time_threshold = Some(time_threshold);
    }
}

#[derive(Clone, Copy)]
struct MockGeoClueLocation {
    point: GeoPoint,
}

#[interface(name = "org.freedesktop.GeoClue2.Location")]
impl MockGeoClueLocation {
    #[zbus(property)]
    fn latitude(&self) -> f64 {
        self.point.latitude
    }

    #[zbus(property)]
    fn longitude(&self) -> f64 {
        self.point.longitude
    }
}

struct MockGeoClueService {
    _connection: zbus::Connection,
}

impl MockGeoClueService {
    fn serve(address: &str, state: Arc<Mutex<MockGeoClueState>>) -> Self {
        let manager = MockGeoClueManager {
            state: Arc::clone(&state),
        };
        let client = MockGeoClueClient { state };
        let location = MockGeoClueLocation {
            point: GeoPoint {
                latitude: 37.7749,
                longitude: -122.4194,
            },
        };
        let connection = pollster::block_on(
            Builder::address(address)
                .name(GEOCLUE_SERVICE_NAME)
                .serve_at(MANAGER_PATH, manager)
                .serve_at(CLIENT_PATH, client)
                .serve_at(LOCATION_PATH, location)
                .build(),
        )
        .expect("mock GeoClue service should start");

        Self {
            _connection: connection,
        }
    }
}

struct SessionBus {
    address: String,
    pid: u32,
}

impl SessionBus {
    fn spawn() -> Self {
        let output = Command::new("dbus-daemon")
            .args([
                "--session",
                "--fork",
                "--print-address=1",
                "--print-pid=1",
                "--nopidfile",
            ])
            .output()
            .expect("dbus-daemon should be available in the linux proof environment");
        assert!(
            output.status.success(),
            "dbus-daemon failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let stdout = String::from_utf8(output.stdout).expect("dbus-daemon stdout should be utf-8");
        let mut lines = stdout.lines();
        let address = lines.next().expect("dbus-daemon should print an address");
        let pid = lines
            .next()
            .expect("dbus-daemon should print a pid")
            .parse::<u32>()
            .expect("dbus-daemon pid should parse");

        Self {
            address: address.to_owned(),
            pid,
        }
    }
}

impl Drop for SessionBus {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg(self.pid.to_string()).status();
    }
}

struct EnvVarGuard {
    key: &'static str,
    previous: Option<OsString>,
}

impl EnvVarGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let previous = env::var_os(key);
        // SAFETY: This test serializes all environment mutation with `ENV_LOCK`
        // and does not spawn additional threads that read the environment.
        // SAFETY: This test serializes all environment mutation with `ENV_LOCK`
        // and does not spawn additional threads that read the process environment.
        #[expect(
            unsafe_code,
            reason = "Rust 2024 requires explicit env mutation acknowledgement."
        )]
        unsafe {
            env::set_var(key, value);
        }

        Self { key, previous }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(previous) => {
                // SAFETY: Matches the serialized environment mutation contract above.
                #[expect(
                    unsafe_code,
                    reason = "Rust 2024 requires explicit env mutation acknowledgement."
                )]
                unsafe {
                    env::set_var(self.key, previous);
                }
            }
            None => {
                // SAFETY: Matches the serialized environment mutation contract above.
                #[expect(
                    unsafe_code,
                    reason = "Rust 2024 requires explicit env mutation acknowledgement."
                )]
                unsafe {
                    env::remove_var(self.key);
                }
            }
        }
    }
}
