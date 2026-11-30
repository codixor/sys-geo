use crate::{
    GeoPoint, PermissionStatus, SysGeoError,
    test_support::{
        LinuxDesktopEnvironment, geoclue_backend_unavailable, linux_should_skip_geoclue_runtime,
    },
};
use std::{
    env,
    path::Path,
    time::{Duration, Instant},
};
use zbus::{Connection, OwnedObjectPath, proxy};

const GEOCLUE_SERVICE_UNAVAILABLE: &str = "GeoClue service is not available on this system";
const DEFAULT_FIX_TIMEOUT: Duration = Duration::from_secs(15);
const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[proxy(
    interface = "org.freedesktop.GeoClue2.Manager",
    default_service = "org.freedesktop.GeoClue2",
    default_path = "/org/freedesktop/GeoClue2/Manager"
)]
trait GeoClueManager {
    async fn get_client(&self) -> zbus::Result<OwnedObjectPath>;
    async fn delete_client(&self, client: OwnedObjectPath) -> zbus::Result<()>;

    #[zbus(property)]
    async fn available_accuracy_level(&self) -> zbus::Result<u32>;
}

#[proxy(
    interface = "org.freedesktop.GeoClue2.Client",
    default_service = "org.freedesktop.GeoClue2"
)]
trait GeoClueClient {
    async fn start(&self) -> zbus::Result<()>;
    async fn stop(&self) -> zbus::Result<()>;

    #[zbus(property)]
    async fn location(&self) -> zbus::Result<OwnedObjectPath>;

    #[zbus(property)]
    async fn set_desktop_id(&self, desktop_id: &str) -> zbus::Result<()>;

    #[zbus(property)]
    async fn set_requested_accuracy_level(&self, accuracy_level: u32) -> zbus::Result<()>;

    #[zbus(property)]
    async fn set_distance_threshold(&self, distance_threshold: u32) -> zbus::Result<()>;

    #[zbus(property)]
    async fn set_time_threshold(&self, time_threshold: u32) -> zbus::Result<()>;
}

#[proxy(
    interface = "org.freedesktop.GeoClue2.Location",
    default_service = "org.freedesktop.GeoClue2"
)]
trait GeoClueLocation {
    #[zbus(property)]
    async fn latitude(&self) -> zbus::Result<f64>;

    #[zbus(property)]
    async fn longitude(&self) -> zbus::Result<f64>;
}

pub(super) async fn detect(timeout: Option<Duration>) -> Result<Option<GeoPoint>, SysGeoError> {
    if should_skip_geoclue_runtime() {
        return Err(geoclue_backend_unavailable(GEOCLUE_SERVICE_UNAVAILABLE));
    }

    let connection = session_connection().await?;
    let manager = GeoClueManagerProxy::new(&connection)
        .await
        .map_err(map_geoclue_error)?;
    let available_accuracy = manager
        .available_accuracy_level()
        .await
        .map_err(map_geoclue_error)?;
    if available_accuracy == 0 {
        return Ok(None);
    }

    let client_path = manager.get_client().await.map_err(map_geoclue_error)?;
    let client = GeoClueClientProxy::builder(&connection)
        .path(client_path.clone())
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
    client.start().await.map_err(map_geoclue_error)?;

    let timeout = timeout.unwrap_or(DEFAULT_FIX_TIMEOUT);
    let started = Instant::now();
    let location_path = loop {
        let location_path = client.location().await.map_err(map_geoclue_error)?;
        if location_path.as_str() != "/" {
            break location_path;
        }

        if started.elapsed() >= timeout {
            let _ = client.stop().await;
            let _ = manager.delete_client(client_path.clone()).await;
            return Err(SysGeoError::Timeout);
        }

        connection.runtime().sleep(POLL_INTERVAL).await;
    };

    let location = GeoClueLocationProxy::builder(&connection)
        .path(location_path)
        .build()
        .await
        .map_err(map_geoclue_error)?;
    let latitude = location.latitude().await.map_err(map_geoclue_error)?;
    let longitude = location.longitude().await.map_err(map_geoclue_error)?;

    let _ = client.stop().await;
    let _ = manager.delete_client(client_path).await;

    validate_geo_point(latitude, longitude).map(Some)
}

pub(super) async fn permission_status() -> Result<PermissionStatus, SysGeoError> {
    if should_skip_geoclue_runtime() {
        return Err(geoclue_backend_unavailable(GEOCLUE_SERVICE_UNAVAILABLE));
    }

    let connection = session_connection().await?;
    let manager = GeoClueManagerProxy::new(&connection)
        .await
        .map_err(map_geoclue_error)?;
    let available_accuracy = manager
        .available_accuracy_level()
        .await
        .map_err(map_geoclue_error)?;

    Ok(if available_accuracy == 0 {
        PermissionStatus::Unsupported
    } else {
        PermissionStatus::Prompt
    })
}

pub(super) async fn request_permission() -> Result<PermissionStatus, SysGeoError> {
    permission_status().await
}

async fn session_connection() -> Result<Connection, SysGeoError> {
    Connection::session()
        .await
        .map_err(|_| SysGeoError::BackendUnavailable(GEOCLUE_SERVICE_UNAVAILABLE))
}

fn should_skip_geoclue_runtime() -> bool {
    linux_should_skip_geoclue_runtime(LinuxDesktopEnvironment {
        explicit_skip: env_var_truthy("SYS_GEO_SKIP_GEOCLUE"),
        flatpak_runtime: env_var_present("FLATPAK_ID"),
        graphical_session: has_graphical_session_hint(),
        session_bus_hint: has_session_bus_hint(),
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

fn has_session_bus_hint() -> bool {
    env_var_present("DBUS_SESSION_BUS_ADDRESS") || xdg_runtime_session_bus_exists()
}

fn xdg_runtime_session_bus_exists() -> bool {
    env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .map(|value| Path::new(&value).join("bus").exists())
        .unwrap_or(false)
}

fn env_var_present(name: &str) -> bool {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .is_some()
}

fn env_var_truthy(name: &str) -> bool {
    env::var_os(name)
        .and_then(|value| value.into_string().ok())
        .map(|value| {
            matches!(
                value.trim().to_ascii_lowercase().as_str(),
                "1" | "true" | "yes" | "on"
            )
        })
        .unwrap_or(false)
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
    if let zbus::Error::MethodError(name, detail, _) = &err {
        let message = detail.clone().unwrap_or_else(|| name.to_string());
        let name = name.as_str();
        if name == "org.freedesktop.DBus.Error.ServiceUnknown"
            || name == "org.freedesktop.DBus.Error.NameHasNoOwner"
        {
            return SysGeoError::BackendUnavailable(GEOCLUE_SERVICE_UNAVAILABLE);
        }
        if name == "org.freedesktop.DBus.Error.AccessDenied" {
            return SysGeoError::PermissionDenied;
        }
        if message.contains("DesktopId") {
            return SysGeoError::PermissionRequired;
        }
        return SysGeoError::platform_failure("geoclue", message);
    }

    SysGeoError::platform_failure("geoclue", err)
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
