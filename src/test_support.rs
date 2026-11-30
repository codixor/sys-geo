use crate::SysGeoError;

#[doc(hidden)]
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinuxDesktopEnvironment {
    pub explicit_skip: bool,
    pub flatpak_runtime: bool,
    pub graphical_session: bool,
    pub session_bus_hint: bool,
}

#[doc(hidden)]
#[must_use]
pub const fn linux_should_skip_geoclue_runtime(env: LinuxDesktopEnvironment) -> bool {
    if env.explicit_skip {
        return true;
    }

    if env.flatpak_runtime {
        return false;
    }

    if !env.graphical_session {
        return true;
    }

    !env.session_bus_hint
}

#[doc(hidden)]
#[must_use]
pub fn geoclue_backend_unavailable(message: &'static str) -> SysGeoError {
    SysGeoError::BackendUnavailable(message)
}
