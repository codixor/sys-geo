#![cfg(target_os = "linux")]

use std::{
    env,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use sys_geo::{
    GeoPoint, PermissionStatus, SysGeoError, detect, detect_with_timeout, permission_status,
    request_permission,
};
use zbus::{OwnedObjectPath, connection::Builder, interface};

const GEOCLUE_SERVICE_NAME: &str = "org.freedesktop.GeoClue2";
const MANAGER_PATH: &str = "/org/freedesktop/GeoClue2/Manager";
const CLIENT_PATH: &str = "/org/freedesktop/GeoClue2/Client0";
const LOCATION_PATH: &str = "/org/freedesktop/GeoClue2/Location0";
const ROOT_PATH: &str = "/";

#[test]
fn linux_geoclue_backend_roundtrip_matches_golden() {
    with_mock(Scenario::Fix, |state| {
        let permission =
            pollster::block_on(permission_status()).expect("permission_status should succeed");
        assert!(matches!(
            pollster::block_on(request_permission()),
            Err(SysGeoError::HostManagedPermission)
        ));
        assert_eq!(state.lock().unwrap().allocated, 0);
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
            state.stops == 1,
            state.deletes == 1,
        );

        assert_eq!(
            actual,
            include_str!("golden/linux_docker_geoclue.txt"),
            "linux GeoClue docker runtime contract drifted",
        );
    });
}

#[test]
fn configuration_failure_deletes_client_before_start() {
    with_mock(Scenario::FailConfiguration, |state| {
        assert!(matches!(
            pollster::block_on(detect()),
            Err(SysGeoError::PlatformFailure { .. })
        ));
        wait_until(|| state.lock().unwrap().deletes > 0);
        let state = state.lock().unwrap();
        assert_eq!(
            (state.allocated, state.started, state.stops, state.deletes),
            (1, false, 0, 1)
        );
    });
}

#[test]
fn access_denied_after_start_is_typed_and_client_is_released() {
    with_mock(Scenario::DenyLocation, |state| {
        let result = pollster::block_on(detect_with_timeout(Duration::from_secs(2)));
        assert!(
            matches!(result, Err(SysGeoError::PermissionDenied)),
            "{result:?}"
        );
        state.lock().unwrap().release_stop = true;
        wait_until(|| state.lock().unwrap().deletes > 0);
        let state = state.lock().unwrap();
        assert_eq!((state.started, state.stops, state.deletes), (true, 1, 1));
    });
}

#[cfg(feature = "geo-ip-fallback")]
#[test]
fn revocation_during_native_lookup_prevents_ip_lookup() {
    use std::net::{IpAddr, Ipv4Addr};
    use sys_geo::{GeoIpFallbackError, GeoIpLookup, detect_with_timeout_and_geo_ip_fallback};

    struct UnexpectedLookup;
    impl GeoIpLookup for UnexpectedLookup {
        fn lookup_ip(&self, _: IpAddr) -> Result<Option<rs_geoip::GeoFix>, rs_geoip::GeoIpError> {
            panic!("IP lookup reached after native permission was revoked")
        }
    }

    with_mock(Scenario::DenyLocation, |state| {
        let result = pollster::block_on(detect_with_timeout_and_geo_ip_fallback(
            Duration::from_secs(2),
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            &UnexpectedLookup,
        ));
        assert!(
            matches!(
                result,
                Err(GeoIpFallbackError::System(SysGeoError::PermissionDenied))
            ),
            "{result:?}"
        );
        state.lock().unwrap().release_stop = true;
        wait_until(|| state.lock().unwrap().deletes > 0);
    });
}

#[test]
fn cancelling_pending_fix_stops_and_deletes_client() {
    with_mock(Scenario::NoFixYet, |state| {
        let lookup = zruntime::spawn(detect());
        wait_until(|| state.lock().unwrap().location_read);
        assert!(pollster::block_on(lookup.cancel()).is_none());
        wait_until(|| state.lock().unwrap().deletes > 0);
        let state = state.lock().unwrap();
        assert_eq!((state.stops, state.deletes), (1, 1));
    });
}

#[test]
fn cancelling_during_stop_continues_cleanup_once() {
    with_mock(Scenario::WaitInStop, |state| {
        let lookup = zruntime::spawn(detect());
        wait_until(|| state.lock().unwrap().stops == 1);
        assert!(pollster::block_on(lookup.cancel()).is_none());
        // Even a missing Stop reply must not keep the connection alive forever.
        wait_until(|| state.lock().unwrap().deletes > 0);
        let mut state = state.lock().unwrap();
        state.release_stop = true;
        assert_eq!((state.stops, state.deletes), (1, 1));
    });
}

#[test]
fn no_available_fix_does_not_imply_a_permission_state() {
    with_mock(Scenario::NoSource, |state| {
        assert_eq!(
            pollster::block_on(permission_status()).unwrap(),
            PermissionStatus::Unknown
        );
        assert!(pollster::block_on(detect()).unwrap().is_none());
        assert_eq!(state.lock().unwrap().allocated, 0);
    });
}

#[test]
fn missing_service_is_reported_as_unavailable() {
    with_mock(Scenario::MissingService, |_| {
        let result = pollster::block_on(permission_status());
        assert!(
            matches!(result, Err(SysGeoError::BackendUnavailable(_))),
            "{result:?}"
        );
    });
}

#[test]
fn timed_detection_expires_during_manager_setup() {
    with_mock(Scenario::SlowManager, |state| {
        let result = pollster::block_on(detect_with_timeout(Duration::from_millis(100)));
        assert!(matches!(result, Err(SysGeoError::Timeout)), "{result:?}");
        assert_eq!(state.lock().unwrap().allocated, 0);
    });
}

fn wait_until(mut condition: impl FnMut() -> bool) {
    let start = Instant::now();
    while !condition() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "mock service transition timed out"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

// Start each test client in its own process with only the private system bus
// reachable. The test process never mutates environment shared by Rust threads.
fn with_mock(scenario: Scenario, run: impl FnOnce(&Mutex<MockGeoClueState>)) {
    let current = thread::current();
    let name = current.name().expect("named test thread");
    if env::var("SYS_GEO_PRIVATE_TEST").as_deref() == Ok(name) {
        let state = Arc::new(Mutex::new(MockGeoClueState {
            scenario,
            ..Default::default()
        }));
        let address = env::var("DBUS_SYSTEM_BUS_ADDRESS").unwrap();
        let _service = (scenario != Scenario::MissingService)
            .then(|| MockGeoClueService::serve(&address, Arc::clone(&state)));
        run(&state);
        return;
    }

    let bus = PrivateBus::spawn();
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env("SYS_GEO_PRIVATE_TEST", name)
        .env("DBUS_SYSTEM_BUS_ADDRESS", &bus.address)
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/dev/null")
        .env("DISPLAY", ":test")
        .env("SYS_GEO_DESKTOP_ID", "sys-geo-linux-docker")
        .env_remove("SYS_GEO_SKIP_GEOCLUE")
        .output()
        .expect("run isolated GeoClue client");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Scenario {
    #[default]
    Fix,
    FailConfiguration,
    DenyLocation,
    NoFixYet,
    WaitInStop,
    NoSource,
    SlowManager,
    MissingService,
}

#[derive(Debug, Default)]
struct MockGeoClueState {
    scenario: Scenario,
    allocated: usize,
    desktop_id: Option<String>,
    requested_accuracy_level: Option<u32>,
    distance_threshold: Option<u32>,
    time_threshold: Option<u32>,
    started: bool,
    location_read: bool,
    stops: usize,
    release_stop: bool,
    deletes: usize,
}

#[derive(Clone)]
struct MockGeoClueManager {
    state: Arc<Mutex<MockGeoClueState>>,
}

#[interface(name = "org.freedesktop.GeoClue2.Manager")]
impl MockGeoClueManager {
    fn get_client(&self) -> OwnedObjectPath {
        self.state.lock().unwrap().allocated += 1;
        CLIENT_PATH.try_into().expect("valid client object path")
    }

    #[allow(clippy::needless_pass_by_value, reason = "owned D-Bus method argument")]
    fn delete_client(&self, client: OwnedObjectPath) {
        assert_eq!(client.as_str(), CLIENT_PATH);
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .deletes += 1;
    }

    #[zbus(property)]
    async fn available_accuracy_level(&self) -> u32 {
        let scenario = self.state.lock().unwrap().scenario;
        match scenario {
            Scenario::NoSource => 0,
            Scenario::SlowManager => {
                futures_timer::Delay::new(Duration::from_secs(1)).await;
                8
            }
            _ => 8,
        }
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

    async fn stop(&self) {
        self.state.lock().unwrap().stops += 1;
        if matches!(
            self.state.lock().unwrap().scenario,
            Scenario::WaitInStop | Scenario::DenyLocation
        ) {
            while !self.state.lock().unwrap().release_stop {
                futures_timer::Delay::new(Duration::from_millis(5)).await;
            }
        }
    }

    #[zbus(property)]
    fn location(&self) -> zbus::fdo::Result<OwnedObjectPath> {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.location_read = true;
        if state.scenario == Scenario::DenyLocation {
            return Err(zbus::fdo::Error::AccessDenied("revoked".into()));
        }
        let path = if state.started && state.scenario != Scenario::NoFixYet {
            LOCATION_PATH
        } else {
            ROOT_PATH
        };
        Ok(path.try_into().expect("valid location object path"))
    }

    #[zbus(property)]
    fn set_desktop_id(&self, desktop_id: &str) -> zbus::fdo::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.scenario == Scenario::FailConfiguration {
            return Err(zbus::fdo::Error::Failed("configuration failed".into()));
        }
        state.desktop_id = Some(desktop_id.to_owned());
        Ok(())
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

struct PrivateBus {
    address: String,
    daemon: Child,
}

impl PrivateBus {
    fn spawn() -> Self {
        let mut daemon = Command::new("dbus-daemon")
            .args([
                concat!(
                    "--config-file=",
                    env!("CARGO_MANIFEST_DIR"),
                    "/tests/fixtures/geoclue-bus.conf"
                ),
                "--nofork",
                "--print-address=1",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start private dbus-daemon");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        assert!(!address.is_empty(), "private dbus-daemon failed to start");
        Self {
            address: address.trim_end().to_owned(),
            daemon,
        }
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}
