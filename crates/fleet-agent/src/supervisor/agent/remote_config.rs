//! The remote configuration channel (CLT-plugins-act-through-the-core): a received configuration
//! applied or handed to the process adapter, and its outcome reported.

use hivevm_opamp::proto::{AgentRemoteConfig, RemoteConfigStatus, RemoteConfigStatuses};
use tracing::{debug, error, info, warn};

use super::AgentState;

impl AgentState {
    /// A configuration stored `APPLYING` and not yet handed to the process adapter, if any.
    pub fn take_pending_apply(&mut self) -> Option<AgentRemoteConfig> {
        self.pending_apply.take()
    }

    /// The verdict on an apply — the process adapter's for a Supervisor-backed Agent, the
    /// Engine's Supervisor-set apply for the self-Agent (CLT-supervisor-set-and-log-level): closes
    /// the `APPLYING` → `APPLIED`/`FAILED` lifecycle (goal 4, end to end).
    ///
    /// A verdict on a hash other than the one the status holds is on an offer the status has
    /// moved past, to one applying or one that failed before its hand-over: it leaves the status
    /// as it is, so the Server's offer of the held hash again stays a repeat
    /// (CLT-supervisor-set-and-log-level §15).
    pub fn config_applied(&mut self, hash: Vec<u8>, result: Result<(), String>) {
        let held = self.protocol.remote_config_status();
        if held.is_some_and(|held| held.last_remote_config_hash != hash) {
            debug!(hash = %hex::encode(&hash), "verdict on a hash no longer applying; status kept");
            return;
        }
        // The self-Agent's offer is persisted only now, on success: its hash is what a restarted
        // Client reports as applied, and that must never get ahead of the file
        // (CLT-plugins-act-through-the-core).
        if let Some(applying) = self.applying.take() {
            if result.is_ok() && applying.config_hash == hash {
                match self.storage.store_remote_config(&applying) {
                    Ok(()) => self.local.applied = Some(applying),
                    Err(e) => warn!(error = %e, "cannot store the applied configuration"),
                }
            }
        }
        self.protocol.set_remote_config_status(match result {
            Ok(()) => config_status(hash, RemoteConfigStatuses::Applied, String::new()),
            Err(error) => config_status(hash, RemoteConfigStatuses::Failed, error),
        });
    }

    /// Whether this Agent's remote configuration status is `APPLYING`: a held self-update waits
    /// for its outcome (CLT-self-update-one-lifecycle §8).
    #[must_use]
    pub fn config_applying(&self) -> bool {
        self.protocol
            .remote_config_status()
            .is_some_and(|status| status.status == RemoteConfigStatuses::Applying as i32)
    }

    /// A configuration still `APPLYING` names `reason` as what it waits for, the second service,
    /// or nothing once `reason` is empty (CLT-service-accounts-sysusers-network §17). Any other
    /// status stays as it is.
    pub(super) fn config_waits(&mut self, reason: &str) {
        let Some(status) = self.protocol.remote_config_status() else {
            return;
        };
        let applying = status.status == RemoteConfigStatuses::Applying as i32;
        if !self.local.managed || !applying || status.error_message == reason {
            return;
        }
        let hash = status.last_remote_config_hash.clone();
        self.protocol.set_remote_config_status(config_status(
            hash,
            RemoteConfigStatuses::Applying,
            reason.to_string(),
        ));
    }

    /// An offer of the hash this Agent is applying or has applied is a report, not an apply
    /// (CLT-supervisor-set-and-log-level §15):
    /// the status it holds is owed again and nothing is stored, handed over or restarted. A Server
    /// answers a heartbeat that crossed its push with the offer again, so one offer arriving twice
    /// is the normal case. A hash whose apply `FAILED` is not held this way and is applied again.
    /// Returns whether `hash` was such a repeat.
    pub(super) fn report_a_repeated_offer(&mut self, hash: &[u8]) -> bool {
        let Some(held) = self.protocol.remote_config_status() else {
            return false;
        };
        let applying_or_applied = held.status == RemoteConfigStatuses::Applying as i32
            || held.status == RemoteConfigStatuses::Applied as i32;
        if !applying_or_applied || held.last_remote_config_hash != hash {
            return false;
        }
        debug!(hash = %hex::encode(hash), "remote configuration offered again; reporting its status");
        let held = held.clone();
        self.protocol.set_remote_config_status(held);
        true
    }

    /// Takes an offered configuration in and reports `APPLYING`; the outcome closes the
    /// lifecycle through [`config_applied`](Self::config_applied). Success and failure alike
    /// carry the hash the status refers to (a rejected configuration is a report, not a silence).
    ///
    /// For a Supervisor-backed Agent the entry files are stored now — the process adapter is
    /// pointed at them — and the apply is handed over as pending. The self-Agent's configuration
    /// is its Supervisor set (CLT-supervisor-set-and-log-level): it is left pending for the
    /// Engine's apply and stored only once that succeeded, so a restart mid-apply reports nothing
    /// as applied and the Server offers again.
    pub(super) fn apply(&mut self, config: &AgentRemoteConfig) {
        let status = if self.local.managed {
            match self.storage.store_remote_config(config) {
                Ok(()) => {
                    info!(hash = %hex::encode(&config.config_hash), "remote configuration stored; applying");
                    self.local.applied = Some(config.clone());
                    self.pending_apply = Some(config.clone());
                    config_status(
                        config.config_hash.clone(),
                        RemoteConfigStatuses::Applying,
                        String::new(),
                    )
                }
                Err(e) => {
                    error!(error = %e, "cannot store the remote configuration");
                    // A refusal, as of an entry name that would leave the config directory, is a
                    // decision on the audit record (SEC-audit-records-chained §18).
                    if e.kind() == std::io::ErrorKind::InvalidInput {
                        if let Some(audit) = &self.local.audit {
                            audit.remote_config_refused(
                                self.local.audited_agent(),
                                &config.config_hash,
                                &e.to_string(),
                            );
                        }
                    }
                    config_status(
                        config.config_hash.clone(),
                        RemoteConfigStatuses::Failed,
                        format!("cannot store the configuration: {e}"),
                    )
                }
            }
        } else {
            info!(hash = %hex::encode(&config.config_hash), "remote configuration received; applying to the supervisor set");
            self.pending_apply = Some(config.clone());
            self.applying = Some(config.clone());
            config_status(
                config.config_hash.clone(),
                RemoteConfigStatuses::Applying,
                String::new(),
            )
        };
        self.protocol.set_remote_config_status(status);
        self.name_the_wait();
    }
}

/// A remote-configuration status for `hash`. `error_message` is empty except for `FAILED`, and
/// for `APPLYING` while the configuration waits for the second service.
pub(super) fn config_status(
    hash: Vec<u8>,
    status: RemoteConfigStatuses,
    error_message: String,
) -> RemoteConfigStatus {
    RemoteConfigStatus {
        last_remote_config_hash: hash,
        status: status as i32,
        error_message,
    }
}
