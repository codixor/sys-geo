use crate::SysGeoError;

#[doc(hidden)]
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinuxDesktopEnvironment {
    pub explicit_skip: bool,
    pub flatpak_runtime: bool,
    pub graphical_session: bool,
    /// Retained for callers of this test helper. `GeoClue` uses the system bus.
    pub session_bus_hint: bool,
}

#[doc(hidden)]
#[must_use]
pub const fn linux_should_skip_geoclue_runtime(env: LinuxDesktopEnvironment) -> bool {
    env.explicit_skip || !(env.flatpak_runtime || env.graphical_session)
}

#[doc(hidden)]
#[must_use]
pub fn geoclue_backend_unavailable(message: &'static str) -> SysGeoError {
    SysGeoError::BackendUnavailable(message)
}
