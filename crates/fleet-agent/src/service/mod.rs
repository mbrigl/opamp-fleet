//! Everything that makes the Client an OS service (CLT-installed-service-capped-log) lives in this module: the daemon
//! runtime with graceful shutdown ([`runtime`]), the versioned install layout ([`layout`]), and
//! the cross-platform service lifecycle ([`manager`]), and the questionnaire's enrolment
//! ([`enrol`]). The Windows SCM runtime shim joins as a `cfg(windows)` submodule.
//!
//! The [`ServiceControl`] trait is the deliberate seam: a future self-update stops, switches, and
//! starts the service through these three calls only, never through service internals.

pub mod enrol;
pub mod layout;
pub mod manager;
pub mod run_as;
pub mod runtime;
#[cfg(windows)]
pub mod windows;
mod windows_config;
pub mod windows_rights;
pub mod withdrawal;

/// Whether an action targets the machine's service manager or the current user's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceLevel {
    /// systemd system unit / launchd `LaunchDaemon` / Windows SCM service — the default: a
    /// fleet client must run without a logged-in user and start at boot.
    System,
    /// The development opt-in (`--user`).
    User,
}

/// The observable state of the installed service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    /// No service is registered under the product's label.
    NotInstalled,
    /// Registered but not running.
    Stopped,
    /// Running.
    Running,
}

impl ServiceState {
    /// A short human-readable description for `service status`.
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            ServiceState::NotInstalled => "not installed",
            ServiceState::Stopped => "installed, stopped",
            ServiceState::Running => "running",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_reads_as_its_description() {
        assert_eq!(ServiceState::NotInstalled.describe(), "not installed");
        assert_eq!(ServiceState::Stopped.describe(), "installed, stopped");
        assert_eq!(ServiceState::Running.describe(), "running");
    }
}
