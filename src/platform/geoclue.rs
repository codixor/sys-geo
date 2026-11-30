use crate::{
    GeoPoint, PermissionStatus, SysGeoError,
    test_support::{
        LinuxDesktopEnvironment, geoclue_backend_unavailable, linux_should_skip_geoclue_runtime,
    },
};
use std::{
    env,
    future::Future,
    io::ErrorKind,
    pin::Pin,
    time::{Duration, Instant},
};
use zbus::{Connection, OwnedObjectPath, fdo, proxy, proxy::CacheProperties};
use zruntime::SharedRuntime;

const GEOCLUE_SERVICE_UNAVAILABLE: &str = "GeoClue service is not available on this system";
const DEFAULT_FIX_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(100);
const CLEANUP_CALL_TIMEOUT: Duration = Duration::from_secs(2);

#[proxy(
    interface = "org.freedesktop.GeoClue2.Manager",
    default_service = "org.freedesktop.GeoClue2",
    default_path = "/org/freedesktop/GeoClue2/Manager"
)]
trait GeoClueManager {
    fn get_client(&self) -> zbus::Result<OwnedObjectPath>;
    fn delete_client(&self, client: OwnedObjectPath) -> zbus::Result<()>;

    #[zbus(property)]
    fn available_accuracy_level(&self) -> zbus::Result<u32>;
}

#[proxy(
    interface = "org.freedesktop.GeoClue2.Client",
    default_service = "org.freedesktop.GeoClue2"
)]
trait GeoClueClient {
    fn start(&self) -> zbus::Result<()>;
    fn stop(&self) -> zbus::Result<()>;

    #[zbus(property)]
    fn location(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    fn set_desktop_id(&self, desktop_id: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_requested_accuracy_level(&self, accuracy_level: u32) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_distance_threshold(&self, distance_threshold: u32) -> zbus::Result<()>;

    #[zbus(property)]
    fn set_time_threshold(&self, time_threshold: u32) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.freedesktop.GeoClue2.Location",
    default_service = "org.freedesktop.GeoClue2"
)]
trait GeoClueLocation {
    #[zbus(property)]
    fn latitude(&self) -> zbus::Result<f64>;

    #[zbus(property)]
    fn longitude(&self) -> zbus::Result<f64>;
}

// Drop can occur while waiting for a fix, Stop, or DeleteClient. Move the same
// partially polled cleanup future onto the runtime so each call runs once.
struct ClientCleanup {
    runtime: SharedRuntime,
    pending: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
}

impl ClientCleanup {
    fn new(
        runtime: SharedRuntime,
        manager: GeoClueManagerProxy<'static>,
        path: OwnedObjectPath,
    ) -> Self {
        let timer = runtime.clone();
        Self {
            runtime,
            pending: Some(Box::pin(async move {
                let _ = timer
                    .timeout(CLEANUP_CALL_TIMEOUT, manager.delete_client(path))
                    .await;
            })),
        }
    }

    fn stop_before_delete(&mut self, client: GeoClueClientProxy<'static>) {
        if let Some(delete) = self.pending.take() {
            let timer = self.runtime.clone();
            self.pending = Some(Box::pin(async move {
                // An unresponsive Stop must still give DeleteClient a chance.
                let _ = timer.timeout(CLEANUP_CALL_TIMEOUT, client.stop()).await;
                delete.await;
            }));
        }
    }

    async fn finish(mut self) {
        if let Some(cleanup) = &mut self.pending {
            cleanup.await;
        }
        self.pending = None;
    }
}

impl Drop for ClientCleanup {
    fn drop(&mut self) {
        if let Some(cleanup) = self.pending.take() {
            self.runtime
                .spawn("GeoClue client cleanup", cleanup)
                .detach();
        }
    }
}

pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    let connection = system_connection().await?;
    let manager = GeoClueManagerProxy::builder(&connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(map_geoclue_error)?;
    let available_accuracy = manager
        .available_accuracy_level()
        .await
        .map_err(map_geoclue_error)?;
    if available_accuracy == 0 {
        return Ok(None);
    }

    let runtime =
        SharedRuntime::current().map_err(|err| SysGeoError::platform_failure("geoclue", err))?;
    let path = manager.get_client().await.map_err(map_geoclue_error)?;
    let mut cleanup = ClientCleanup::new(runtime, manager, path.clone());
    // Preserve provider failures (especially revocation) immediately. The
    // guard finishes cleanup in the background if a result or deadline fails.
    let result = read_client(&connection, path, available_accuracy, timeout, &mut cleanup).await?;
    cleanup.finish().await;
    Ok(result)
}

async fn read_client(
    connection: &Connection,
    path: OwnedObjectPath,
    available_accuracy: u32,
    timeout: Option<Duration>,
    cleanup: &mut ClientCleanup,
) -> Result<Option<GeoPoint>, SysGeoError> {
    let client = GeoClueClientProxy::builder(connection)
        .path(path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(map_geoclue_error)?;

    let desktop_id = desktop_id();
    client
        .set_desktop_id(&desktop_id)
        .await
        .map_err(map_geoclue_error)?;
    client
        .set_requested_accuracy_level(available_accuracy)
        .await
        .map_err(map_geoclue_error)?;
    client
        .set_distance_threshold(0)
        .await
        .map_err(map_geoclue_error)?;
    client
        .set_time_threshold(0)
        .await
        .map_err(map_geoclue_error)?;
    // Start may reach the service even if its reply is never received.
    cleanup.stop_before_delete(client.clone());
    client.start().await.map_err(map_geoclue_error)?;

    let timeout = timeout.unwrap_or(DEFAULT_FIX_TIMEOUT);
    let started = Instant::now();
    let location_path = loop {
        let location_path = client.location().await.map_err(map_geoclue_error)?;
        if location_path.as_str() != "/" {
            break location_path;
        }

        if started.elapsed() >= timeout {
            return Err(SysGeoError::Timeout);
        }

        futures_timer::Delay::new(POLL_INTERVAL.min(timeout.saturating_sub(started.elapsed())))
            .await;
    };

    let location = GeoClueLocationProxy::builder(connection)
        .path(location_path)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(map_geoclue_error)?;
    let latitude = location.latitude().await.map_err(map_geoclue_error)?;
    let longitude = location.longitude().await.map_err(map_geoclue_error)?;

    GeoPoint {
        latitude,
        longitude,
    }
    .validated()
    .map(Some)
}

pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    let connection = system_connection().await?;
    let manager = GeoClueManagerProxy::builder(&connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(map_geoclue_error)?;
    // This property confirms the service is reachable. GeoClue exposes no
    // per-app consent query, regardless of the currently available accuracy.
    manager
        .available_accuracy_level()
        .await
        .map_err(map_geoclue_error)?;

    Ok(PermissionStatus::Unknown)
}

#[allow(clippy::unused_async, reason = "shared async platform interface")]
pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    Err(SysGeoError::HostManagedPermission)
}

async fn system_connection() -> Result<Connection, SysGeoError> {
    if should_skip_geoclue_runtime() {
        return Err(geoclue_backend_unavailable(GEOCLUE_SERVICE_UNAVAILABLE));
    }
    Connection::system().await.map_err(map_geoclue_error)
}

fn should_skip_geoclue_runtime() -> bool {
    linux_should_skip_geoclue_runtime(LinuxDesktopEnvironment {
        explicit_skip: env_var_truthy("SYS_GEO_SKIP_GEOCLUE"),
        flatpak_runtime: env_var_present("FLATPAK_ID"),
        graphical_session: has_graphical_session_hint(),
        ..LinuxDesktopEnvironment::default()
    })
}

fn has_graphical_session_hint() -> bool {
    [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "MIR_SOCKET",
        "XDG_CURRENT_DESKTOP",
        "DESKTOP_SESSION",
        "KDE_FULL_SESSION",
        "GNOME_DESKTOP_SESSION_ID",
    ]
    .into_iter()
    .any(env_var_present)
}

fn env_var_present(name: &str) -> bool {
    env::var_os(name).is_some_and(|value| !value.is_empty())
}

fn env_var_truthy(name: &str) -> bool {
    env::var_os(name)
        .and_then(|value| value.into_string().ok())
        .is_some_and(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
}

fn desktop_id() -> String {
    env::var("SYS_GEO_DESKTOP_ID")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            env::current_exe()
                .ok()
                .and_then(|path| {
                    path.file_stem()
                        .map(|stem| stem.to_string_lossy().into_owned())
                })
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(|| "sys-geo".to_owned())
}

fn map_geoclue_error(err: zbus::Error) -> SysGeoError {
    match &err {
        zbus::Error::FDO(error) => match error.as_ref() {
            fdo::Error::AccessDenied(_) | fdo::Error::AuthFailed(_) => {
                return SysGeoError::PermissionDenied;
            }
            fdo::Error::InteractiveAuthorizationRequired(_) => {
                return SysGeoError::PermissionRequired;
            }
            fdo::Error::ServiceUnknown(_)
            | fdo::Error::NameHasNoOwner(_)
            | fdo::Error::NoServer(_) => {
                return SysGeoError::BackendUnavailable(GEOCLUE_SERVICE_UNAVAILABLE);
            }
            fdo::Error::Failed(detail) if detail.contains("DesktopId") => {
                return SysGeoError::PermissionRequired;
            }
            _ => {}
        },
        zbus::Error::Connection(cause, _) | zbus::Error::InputOutput(cause) => match cause.kind() {
            ErrorKind::PermissionDenied => return SysGeoError::PermissionDenied,
            ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
                return SysGeoError::BackendUnavailable(GEOCLUE_SERVICE_UNAVAILABLE);
            }
            _ => {}
        },
        zbus::Error::MethodError(_, Some(detail), _) if detail.contains("DesktopId") => {
            return SysGeoError::PermissionRequired;
        }
        _ => {}
    }

    SysGeoError::platform_failure("geoclue", err)
}
