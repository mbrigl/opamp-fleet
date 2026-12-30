//! The package channel (PKG-signed-packages-and-delivery, CLT-self-update-one-lifecycle): an offer
//! checked and taken or refused, the download and install in flight, and the `PackageStatuses` this
//! Agent reports about them.

use hivevm_opamp::proto::{
    AgentCapabilities, PackageAvailable, PackageDownloadDetails, PackageStatus, PackageStatusEnum,
    PackageStatuses, PackageType,
};
use tracing::{error, info, warn};

use super::{AgentState, Handled, Local};
use crate::supervisor::ports::{
    AuditRecord, HighWaterMarks, InstalledPackage, PackageEcho, PackageFloors,
};

impl AgentState {
    /// Opts this Agent into package delivery (PKG-signed-packages-and-delivery): declares
    /// `AcceptsPackages` and `ReportsPackageStatuses`, and restores what it last installed so a
    /// restarted Client reports the version it runs and is not re-offered it.
    ///
    /// It consents; it does not choose. Which artifact arrives is decided on the Server, so a
    /// rollout is aimed centrally rather than from this host's file.
    ///
    /// For a Supervisor the restored record also seeds the high-water mark of its Agent type
    /// (PKG-versions-high-water-mark-floor §9), and a record whose version is not SemVer is dropped
    /// with a warning (PKG-versions-high-water-mark-floor §10): nothing enters the mark from it,
    /// and the Agent reports no version for it.
    pub fn accept_packages(&mut self) {
        self.local.accepts_packages = true;
        self.local.installed_package = self.storage.load_package();
        if self.local.managed {
            self.restore_supervisor_record();
            self.restore_package_echo();
        }
        self.declare_capability(AgentCapabilities::AcceptsPackages);
        self.declare_capability(AgentCapabilities::ReportsPackageStatuses);
    }

    /// Hands this Supervisor the high-water marks it shares with every other Supervisor of the
    /// Client (PKG-versions-high-water-mark-floor §8). Set before
    /// [`accept_packages`](Self::accept_packages), which seeds the mark from the installed record.
    #[must_use]
    pub fn with_high_water(mut self, marks: std::sync::Arc<dyn HighWaterMarks>) -> Self {
        self.local.high_water = Some(marks);
        self
    }

    /// Hands this Agent the floors every Agent of the Client shares
    /// (PKG-versions-high-water-mark-floor §17).
    pub fn set_floors(&mut self, floors: std::sync::Arc<dyn PackageFloors>) {
        self.local.floors = Some(floors);
    }

    /// Hands this Agent the record its refusals go on (SEC-audit-records-chained §18).
    pub fn set_audit(&mut self, audit: std::sync::Arc<dyn AuditRecord>) {
        self.local.audit = Some(audit);
    }

    /// Why an offer of `version` is refused by this Supervisor's floor
    /// (PKG-versions-high-water-mark-floor §18): it orders below the floor kept for its Agent type,
    /// or the floors cannot be read. `None` for the Client's own Agent, whose self-update holds it
    /// to its floor (PKG-versions-high-water-mark-floor §21).
    pub fn floor_refusal(&self, version: &str) -> Option<String> {
        self.local.floor_refusal(version)
    }

    /// A Supervisor's restored record, held to the SemVer rule and entered into the mark.
    fn restore_supervisor_record(&mut self) {
        let Some(installed) = &self.local.installed_package else {
            return;
        };
        if !hivevm_release::version::is_semver(&installed.version) {
            warn!(
                supervisor = %self.local.instance_name, version = %installed.version,
                "the installed-package record names a version that is not SemVer; dropping it — \
                 the program keeps running, and a rollout of a SemVer version reaches it as a \
                 first rollout"
            );
            self.local.installed_package = None;
            if let Err(e) = self.storage.forget_package() {
                warn!(error = %e, "cannot drop the installed package record");
            }
            return;
        }
        if let Some(marks) = &self.local.high_water {
            marks.raise(&self.local.service_name, &installed.version);
        }
    }

    /// A Supervisor's recorded failure, echoed and reported from the first report on
    /// (CLT-supervisor-set-and-log-level §42): the package is `InstallFailed` with the
    /// recorded error, beside the installed package it still runs.
    fn restore_package_echo(&mut self) {
        let Some(echo) = self.storage.load_package_echo() else {
            return;
        };
        // The store holds the hashes to hex; one that is not is no echo.
        let (Ok(aggregate), Ok(offered_hash)) = (
            hex::decode(&echo.all_packages_hash_hex),
            hex::decode(&echo.offered_hash_hex),
        ) else {
            return;
        };
        let local = &mut self.local;
        local.offered_all_packages_hash = aggregate.clone();
        local.echoed_all_packages_hash = aggregate.clone();
        local.recorded_echo = Some(aggregate);
        local.offered_name = Some(echo.name);
        if echo.uninstall {
            // An uninstall's failure names no offered package
            // (PKG-uninstall-explicit-until-put-back §13).
            local.uninstall_error = echo.error;
            return;
        }
        local.server_offered = Some((echo.offered_version, offered_hash));
        local.package_error = echo.error;
    }

    /// Whether this Agent keeps the echo of a failed offer in its own state: a Supervisor's.
    /// The Client's own Agent keeps it with its self-update (CLT-self-update-one-lifecycle).
    fn keeps_package_echo(&self) -> bool {
        self.local.managed && self.local.expected_package.is_none()
    }

    /// Records the failure this Agent is about to report, before the report
    /// (CLT-supervisor-set-and-log-level §41). `offered` is the package of the offer, where the
    /// offer named one; else the status names what the Agent reports now.
    fn record_failure(&mut self, offered: Option<(&str, &PackageAvailable)>) {
        if !self.keeps_package_echo() {
            return;
        }
        let local = &self.local;
        let (name, offered_version, offered_hash) = match offered {
            Some((name, available)) => (
                name.to_string(),
                available.version.clone(),
                available.hash.clone(),
            ),
            None => {
                let (version, hash) = local.server_offered.clone().unwrap_or_default();
                let name = local
                    .package_name()
                    .unwrap_or_else(|| local.service_name.clone());
                (name, version, hash)
            }
        };
        let uninstall = !local.uninstall_error.is_empty();
        let error = if uninstall {
            local.uninstall_error.clone()
        } else if local.package_error.is_empty() {
            local.offer_error.clone()
        } else {
            local.package_error.clone()
        };
        let aggregate = local.echoed_all_packages_hash.clone();
        let echo = PackageEcho {
            all_packages_hash_hex: hex::encode(&aggregate),
            name,
            offered_version,
            offered_hash_hex: hex::encode(offered_hash),
            error,
            uninstall,
        };
        match self.storage.store_package_echo(&echo) {
            Ok(()) => self.local.recorded_echo = Some(aggregate),
            Err(e) => warn!(
                supervisor = %self.local.instance_name, error = %e,
                "cannot record the echo of the failed package; a restart offers it again"
            ),
        }
    }

    /// Removes the recorded failure (CLT-supervisor-set-and-log-level §43).
    fn forget_failure(&mut self) {
        if !self.keeps_package_echo() {
            return;
        }
        self.local.recorded_echo = None;
        if let Err(e) = self.storage.forget_package_echo() {
            warn!(
                supervisor = %self.local.instance_name, error = %e,
                "cannot remove the recorded echo of a failed package"
            );
        }
    }

    /// Takes a package offer: an offer of another aggregate than the recorded failure's ends that
    /// record, and a refusal records its own (CLT-supervisor-set-and-log-level §41 and §43).
    pub(super) fn take_package_offer(
        &mut self,
        offer: &hivevm_opamp::proto::PackagesAvailable,
        handled: &mut Handled,
    ) {
        if !self.local.accepts_packages {
            return;
        }
        if self.local.recorded_echo.as_ref() != Some(&offer.all_packages_hash) {
            self.forget_failure();
        }
        self.local.handle_package_offer(offer, handled);
        if handled.refused_offer {
            let top_level = offer
                .packages
                .iter()
                .find(|(_, available)| available.r#type != PackageType::Addon as i32)
                .map(|(name, available)| (name.as_str(), available));
            self.record_failure(top_level);
        }
    }

    /// Opts this Agent into package delivery for **one named package only**
    /// (CLT-self-update-one-lifecycle) — what the Client's own Agent does. A Supervisor takes
    /// whichever top-level package the Server offers it, because the worst case there is a Managed
    /// Process that will not start and is rolled back. The Client has no such safety net: a package
    /// written over this binary takes the host out of reach for good. So this side matches the name
    /// and refuses everything else.
    ///
    /// The restored record is held against the version this binary *is*, and dropped when the two
    /// are not the same release. `service uninstall` deliberately keeps the install layout and the
    /// state (CLT-installed-service-and-layout), so an operator who reinstalls an older Client
    /// comes up on top of the record its successor wrote — and reporting that record would tell the
    /// Server this host runs a version it does not have. Worse than the wrong line in the fleet
    /// view: the offer is gated on the hash inside it, so the Server would never offer this host
    /// the package again. A record that does not name the running binary is a record about a binary
    /// that is gone.
    pub fn accept_packages_named(&mut self, name: String) {
        self.accept_packages();
        let running = fleet_core::version::current();
        if let Some(installed) = &self.local.installed_package {
            // Not string equality: the record holds the version the operator uploaded (`1.2.3`)
            // and this binary calls itself `1.2.3+a1b2c3d`. The same comparison the self-update
            // probe makes before a version is ever pointed at
            // (OPS-each-program-stamps-its-version).
            if !hivevm_release::version::same_release(&installed.version, running) {
                warn!(
                    recorded = %installed.version, running = %running,
                    "the installed package record does not name the version this Client runs; \
                     discarding it, so the Server can offer the package again"
                );
                self.local.installed_package = None;
                if let Err(e) = self.storage.forget_package() {
                    warn!(error = %e, "cannot drop the stale installed package record");
                }
            }
        }
        self.local.expected_package = Some(name);
    }

    /// Whether this Agent takes Server-offered packages (PKG-signed-packages-and-delivery) — the
    /// self-Agent unless `[packages] self_update = false` withdraws the consent
    /// (CLT-self-update-one-lifecycle), and every Supervisor, since every Managed Process is one
    /// this Client installs (CLT-plugins-act-through-the-core). Read without side effects, so a
    /// startup check can ask it before anything is polled.
    pub fn accepts_packages(&self) -> bool {
        self.protocol.declares(AgentCapabilities::AcceptsPackages)
    }

    /// Records how far the artifact download has got (PKG-signed-packages-and-delivery), so the
    /// next report carries `Downloading` with the details. The Baseline only *permits* these
    /// interim reports; without them a multi-hundred-megabyte download is indistinguishable from a
    /// stuck install.
    pub fn package_downloading(&mut self, details: PackageDownloadDetails) {
        self.local.downloading = Some(details);
        self.protocol.package_status_changed();
    }

    /// Whether this Agent still waits for a package it was offered: an uninstall that began
    /// meanwhile withdrew it.
    pub fn awaits_package(&self) -> bool {
        self.local.installing.is_some()
    }

    /// Deletes a verified artifact this Agent will not install, through its storage: the core
    /// touches no file itself (PKG-uninstall-explicit-until-put-back §12).
    pub fn discard_download(&self, staged: &std::path::Path) {
        self.storage.discard_download(staged);
    }

    /// The artifact is downloaded and verified; what follows is the Supervisor applying it, which
    /// the Baseline reports as `Installing` rather than `Downloading`.
    pub fn package_downloaded(&mut self) {
        self.local.downloading = None;
        self.protocol.package_status_changed();
        self.name_the_wait();
    }

    /// A package `Installing` names `reason` as what it waits for, the second service, or nothing
    /// once `reason` is empty (CLT-service-accounts-sysusers-network §17); the outcome replaces it.
    /// A package still
    /// downloading, and a status other than `Installing`, stay as they are.
    ///
    /// Returns whether the status changed, so a caller owes a report only for a change.
    pub(crate) fn package_waits(&mut self, reason: &str) -> bool {
        let local = &mut self.local;
        let installing = local.installing.is_some() && local.downloading.is_none();
        if !installing || local.package_error == reason {
            return false;
        }
        local.package_error = reason.to_string();
        self.protocol.package_status_changed();
        true
    }

    /// This version of the Client is on probation until `deadline`, in UTC, in RFC 3339 form. Its
    /// own package reports `Installing` with `on probation until <deadline>` where it would
    /// report `Installed`, and an offer of this version echoes nothing until the commit
    /// (CLT-self-update-one-lifecycle §31).
    pub fn on_probation(&mut self, deadline: &str) {
        self.local.probation = Some(format!("on probation until {deadline}"));
        self.protocol.package_status_changed();
    }

    /// This version of the Client committed: its own package reports `Installed`, and echoes the
    /// aggregate of an offer of this version that came during the probation
    /// (CLT-self-update-one-lifecycle §32). Returns whether the status changed, so
    /// a caller owes a report only for a change.
    pub fn probation_committed(&mut self) -> bool {
        let local = &mut self.local;
        if local.probation.take().is_none() {
            return false;
        }
        if let Some(aggregate) = local.probation_echo.take() {
            local.echoed_all_packages_hash = aggregate;
        }
        self.protocol.package_status_changed();
        true
    }

    /// The aggregate of the last offer this Agent took (`all_packages_hash`), which a package
    /// applied after it echoes.
    #[must_use]
    pub fn offered_all_packages_hash(&self) -> &[u8] {
        &self.local.offered_all_packages_hash
    }

    /// Takes the aggregate of an offer an earlier process of this Client took, as the one the next
    /// [`package_applied`](Self::package_applied) echoes (CLT-self-update-one-lifecycle §36). A
    /// self-update ends in the process after the one that was offered it; echoing nothing there
    /// leaves the Server offering the same bytes again, and a version rolled back installs the
    /// failed one once more.
    pub fn offered_earlier(&mut self, all_packages_hash: Vec<u8>) {
        self.local.offered_all_packages_hash = all_packages_hash;
    }

    /// Echoes the aggregate of an offer an earlier process of this Client took and rolled back,
    /// from this start on: a retry recorded for it holds its delay across restarts
    /// (CLT-self-update-one-lifecycle §42).
    pub fn echo_earlier(&mut self, all_packages_hash: Vec<u8>) {
        if self.local.echoed_all_packages_hash == all_packages_hash {
            return;
        }
        self.local.offered_all_packages_hash = all_packages_hash.clone();
        self.local.echoed_all_packages_hash = all_packages_hash;
        self.protocol.package_status_changed();
    }

    /// Stops echoing `all_packages_hash`, so the Server offers its set again
    /// (CLT-self-update-one-lifecycle §44). The echo becomes none: an offer installed in this
    /// process since the rollback would have been of another aggregate, and would have ended the
    /// retry. Returns whether the echo was that aggregate and is withdrawn.
    pub fn withdraw_echo(&mut self, all_packages_hash: &[u8]) -> bool {
        if self.local.echoed_all_packages_hash != all_packages_hash {
            return false;
        }
        self.local.echoed_all_packages_hash.clear();
        self.protocol.package_status_changed();
        true
    }

    /// Closes a package's lifecycle the Supervisor applied (PKG-signed-packages-and-delivery):
    /// `Ok(version)` records it Installed and persists it; `Err` reports InstallFailed (the binary
    /// was rolled back). Either way the offered aggregate is echoed, so the Server stops
    /// re-offering the same bytes — a refusal is a report, not a loop.
    pub fn package_applied(&mut self, hash: Vec<u8>, result: Result<String, String>) {
        let local = &mut self.local;
        // What the process adapter applied before an uninstall, or withdrew for it, is deleted by
        // it: its outcome is the uninstall's (PKG-uninstall-explicit-until-put-back §12).
        if local.uninstalling {
            info!(supervisor = %local.instance_name, "an install the uninstall overtakes ends with it");
            return;
        }
        // Keep the name the outcome is about: `installing` is cleared here, and a failure leaves
        // no installed record to fall back on, but the status still has to name its package.
        if let Some(name) = local.installing.as_ref().map(|d| d.name.clone()) {
            local.offered_name = Some(name);
        }
        local.installing = None;
        local.downloading = None;
        match result {
            Ok(version) => {
                let installed = InstalledPackage {
                    name: local.package_name().unwrap_or_default(),
                    version: version.clone(),
                    hash_hex: hex::encode(&hash),
                };
                if let Err(e) = self.storage.store_package(&installed) {
                    warn!(error = %e, "cannot persist the installed package record");
                }
                // The program survived the apply grace: its Agent type's mark rises to it
                // (PKG-versions-high-water-mark-floor §8). A rollback is an `Err` and moves
                // nothing.
                if local.expected_package.is_none() {
                    if let Some(marks) = &local.high_water {
                        marks.raise(&local.service_name, &version);
                    }
                }
                info!(version = %version, "package installed");
                local.installed_package = Some(installed);
                local.package_error.clear();
                local.echoed_all_packages_hash = local.offered_all_packages_hash.clone();
                // The description states the installed Package's version
                // (SRV-deployments-and-pinned-rollouts §25), and only a full report carries
                // the description.
                self.protocol.force_full();
                self.forget_failure();
            }
            Err(error) => {
                error!(error = %error, "package installation failed");
                local.package_error = error;
                local.echoed_all_packages_hash = local.offered_all_packages_hash.clone();
                self.record_failure(None);
            }
        }
        self.protocol.package_status_changed();
    }

    /// Closes an uninstall the process adapter ran (PKG-uninstall-explicit-until-put-back §12 and
    /// §13). `Ok` drops the installed record, so the package is omitted from the statuses, and
    /// echoes the offered aggregate. `Err` reports `UninstallFailed` with the reason, echoes the
    /// aggregate too, and records the failure so a restarted Client reports it again; the
    /// Supervisor still has the package it reports.
    ///
    /// An `Ok` with no uninstall running or failed is a tombstone of an earlier run reaped at
    /// the start, and ends nothing; one that ends a failure is the reap of what it left.
    pub fn package_removed(&mut self, result: Result<(), String>) {
        let local = &mut self.local;
        if !local.uninstalling && local.uninstall_error.is_empty() {
            return;
        }
        local.uninstalling = false;
        // A Package offered again while the uninstall ran ends it
        // (PKG-uninstall-explicit-until-put-back): its install reports, and installs over what is
        // left.
        if local.installing.is_some() {
            local.uninstall_error.clear();
            match result {
                Ok(()) => {
                    info!(supervisor = %local.instance_name, "package uninstalled; the package offered again installs");
                    local.installed_package = None;
                    if let Err(e) = self.storage.forget_package() {
                        warn!(error = %e, "cannot drop the installed package record");
                    }
                }
                Err(error) => {
                    warn!(supervisor = %local.instance_name, error = %error, "package uninstall failed; the package offered again installs over it");
                }
            }
            self.protocol.package_status_changed();
            return;
        }
        match result {
            Ok(()) => {
                info!(supervisor = %local.instance_name, "package uninstalled");
                if let Err(e) = self.storage.forget_package() {
                    warn!(error = %e, "cannot drop the installed package record");
                }
                let local = &mut self.local;
                local.installed_package = None;
                local.offered_name = None;
                local.server_offered = None;
                local.package_error.clear();
                local.uninstall_error.clear();
                if local.installing.is_none() {
                    local.echoed_all_packages_hash = local.offered_all_packages_hash.clone();
                }
                self.forget_failure();
            }
            Err(error) => {
                error!(supervisor = %local.instance_name, error = %error, "package uninstall failed");
                local.uninstall_error = error;
                local.echoed_all_packages_hash = local.offered_all_packages_hash.clone();
                self.record_failure(None);
            }
        }
        self.protocol.package_status_changed();
    }
}

impl Local {
    /// The package this Agent is processing or has: the one being installed, else the installed
    /// one, else the one last offered — and for the Client's own Agent, else the one it consents
    /// to, which it knows from its own configuration before any offer arrives
    /// (CLT-self-update-one-lifecycle).
    ///
    /// That last fallback is what lets this Client state a version for its own package from the
    /// first report on. A Supervisor has no such name: which package it gets is the Server's
    /// choice, so before an offer there is nothing to key a status by, and `None` is then the
    /// whole of "all packages the Agent has".
    fn package_name(&self) -> Option<String> {
        self.installing
            .as_ref()
            .map(|d| d.name.clone())
            .or_else(|| self.installed_package.as_ref().map(|p| p.name.clone()))
            .or_else(|| self.offered_name.clone())
            .or_else(|| self.expected_package.clone())
    }

    /// This Agent's package status as one `PackageStatuses`: its single package's state, plus the
    /// `server_provided_all_packages_hash` the Server compares to gate re-offering.
    pub(super) fn package_statuses(&self) -> PackageStatuses {
        // Every package the Agent has or is processing — which is at most one, and none until
        // the Server has offered something. The aggregate still rides an empty map: it is what
        // tells the Server this Agent is in sync with an offer of nothing.
        let Some(name) = self.package_name() else {
            return PackageStatuses {
                packages: Default::default(),
                server_provided_all_packages_hash: self.echoed_all_packages_hash.clone(),
                error_message: self.offer_error.clone(),
            };
        };
        // `agent_has_*` is what the Agent actually runs — the last successful install, if any.
        //
        // For the Client's own Agent there is one without an install record too: *this process*. A
        // Client that arrived by `.deb`, `.rpm`, MSI or by hand has installed no package, and
        // reporting nothing there says "nothing installed under this name" — which is precisely the
        // answer (SRV-deployments-and-pinned-rollouts) that lets a Set of the version it already
        // runs reach it, and a Set *older* than it downgrade it. The binary knows what it is; the
        // record only says how it got here.
        let (has_version, has_hash) = self
            .installed_package
            .as_ref()
            .map(|p| {
                (
                    p.version.clone(),
                    hex::decode(&p.hash_hex).unwrap_or_default(),
                )
            })
            .or_else(|| {
                // The *identity* of what this binary reports, not the whole string: a version
                // recorded by an install carries the operator's spelling, without the build
                // metadata this binary appends (OPS-each-program-stamps-its-version), and the two
                // have to read alike in the fleet view. Nothing is lost — metadata takes no part in
                // a comparison.
                self.expected_package.as_ref().and_then(|_| {
                    hivevm_release::version::identity(fleet_core::version::current())
                        .map(|version| (version.to_string(), Vec::new()))
                })
            })
            .unwrap_or_default();
        // A version on probation has not met the commit's bar yet: what would read `Installed`
        // reads `Installing`, and names the deadline (CLT-self-update-one-lifecycle
        // §31).
        let probation = self
            .probation
            .as_ref()
            .filter(|_| self.installing.is_none() && self.package_error.is_empty());
        // An uninstall reports neither an offered version nor an offered hash
        // (PKG-uninstall-explicit-until-put-back §11 and §13).
        // A Package offered again while the uninstall runs is reported as its install is.
        if self.installing.is_none() && (self.uninstalling || !self.uninstall_error.is_empty()) {
            let (status, error_message) = if self.uninstalling {
                (PackageStatusEnum::Uninstalling, String::new())
            } else {
                (
                    PackageStatusEnum::UninstallFailed,
                    self.uninstall_error.clone(),
                )
            };
            let package = PackageStatus {
                name: name.clone(),
                agent_has_version: has_version,
                agent_has_hash: has_hash,
                status: status as i32,
                error_message,
                ..PackageStatus::default()
            };
            return PackageStatuses {
                packages: [(name, package)].into(),
                server_provided_all_packages_hash: self.echoed_all_packages_hash.clone(),
                error_message: self.offer_error.clone(),
            };
        }
        let status = if self.downloading.is_some() {
            // Still fetching the artifact. Reported apart from `Installing` because a download of
            // a few hundred megabytes is the part that takes minutes — the Server would otherwise
            // watch a silent `Installing` and have no way to tell progress from a hang.
            PackageStatusEnum::Downloading
        } else if self.installing.is_some() {
            // Downloaded and verified; the Supervisor is applying it.
            PackageStatusEnum::Installing
        } else if !self.package_error.is_empty() {
            // The last attempt failed — a refusal is a report, not a silence.
            PackageStatusEnum::InstallFailed
        } else if probation.is_some() {
            PackageStatusEnum::Installing
        } else if !has_version.is_empty() {
            // Installed, whether a package put it there or an installer did: the status describes
            // what is on the host under this name, not how it arrived.
            PackageStatusEnum::Installed
        } else {
            PackageStatusEnum::InstallPending
        };
        let (offered_version, offered_hash) = self
            .server_offered
            .clone()
            .unwrap_or_else(|| (String::new(), Vec::new()));
        let package = PackageStatus {
            name: name.clone(),
            // While installing this is still the old one (we have not switched yet).
            agent_has_version: has_version,
            agent_has_hash: has_hash,
            server_offered_version: offered_version,
            server_offered_hash: offered_hash,
            status: status as i32,
            error_message: probation.unwrap_or(&self.package_error).clone(),
            // "Should only be set if status is Downloading" — so it rides exactly that status.
            download_details: self.downloading,
        };
        PackageStatuses {
            packages: [(name, package)].into(),
            server_provided_all_packages_hash: self.echoed_all_packages_hash.clone(),
            error_message: self.offer_error.clone(),
        }
    }

    /// Reacts to a `PackagesAvailable` offer: the Server selected what this Agent may have
    /// (PKG-signed-packages-and-delivery), so this side takes the one **top-level** package out of
    /// the offer — the binary of its Managed Process — and ignores addons, which a Supervisor has
    /// no way to apply.
    fn handle_package_offer(
        &mut self,
        offer: &hivevm_opamp::proto::PackagesAvailable,
        handled: &mut Handled,
    ) {
        if !self.accepts_packages {
            return;
        }
        self.offered_all_packages_hash = offer.all_packages_hash.clone();
        // Only an offer of the version on probation is echoed at the commit.
        let earlier = self.probation_echo.take();
        // The Baseline: "There is normally only one top-level package, which implements the
        // primary functionality of the Agent." The Server refuses to create an overlap, so more
        // than one here means a peer that does not — refused rather than picked from at random.
        let mut top_level = offer
            .packages
            .iter()
            .filter(|(_, available)| available.r#type != PackageType::Addon as i32);
        let Some((name, available)) = top_level.next() else {
            // Nothing top-level for us. An empty offer is simply "nothing for this Agent"; an
            // offer of addons only is an operator error — a Supervisor replaces one binary and
            // knows nothing about addons — so that one is reported rather than passed over.
            if offer.packages.is_empty() {
                if self.begins_uninstall(handled) {
                    return;
                }
                self.echoed_all_packages_hash = offer.all_packages_hash.clone();
                self.package_status_owed = true;
            } else {
                error!(
                    packages = offer.packages.len(),
                    "refusing an offer of addons only: this Client installs top-level packages only"
                );
                self.refuse_offer(
                    offer,
                    "top_level",
                    "this Client installs top-level packages only; the offer carries addons only"
                        .to_string(),
                    handled,
                );
            }
            return;
        };
        // A Package offered ends the failure of the uninstall before it
        // (PKG-uninstall-explicit-until-put-back §13).
        self.uninstall_error.clear();
        if let Some((second, _)) = top_level.next() {
            error!(
                first = %name, second = %second,
                "refusing an offer with two top-level packages: an Agent has one binary to replace"
            );
            self.refuse_offer(
                offer,
                "top_level",
                format!(
                    "the Server offered two top-level packages ({name:?} and {second:?}); \
                     an Agent has one binary to replace"
                ),
                handled,
            );
            return;
        }
        let name = name.clone();
        // The Client's own Agent takes one named package and nothing else
        // (CLT-self-update-one-lifecycle). A fleet-wide package with an empty Selector reaches
        // every consenting Agent, so without this an artifact meant for a Collector would be
        // written over this binary and the host would be gone. Refused and reported, never silently
        // ignored.
        if let Some(expected) = self.expected_package.as_ref().filter(|e| **e != name) {
            error!(
                offered = %name, expected = %expected,
                "refusing a package this Agent was not configured to take"
            );
            let error = format!(
                "this Agent installs only the package {expected:?}; the Server offered {name:?}"
            );
            self.refuse_offer(offer, "name", error, handled);
            return;
        }
        // A Supervisor takes a package for its own Agent type and nothing else, only under a
        // SemVer version, and never one below what it runs or below the highest version this
        // Client has installed for the type (PKG-versions-high-water-mark-floor §7). The signature
        // binds the artifact to its type and version, but says nothing about how that version
        // orders against another, so the order is this side's to hold — against a Server that
        // offers an old, validly signed build.
        if self.expected_package.is_none() {
            let mark = match self
                .high_water
                .as_ref()
                .map(|marks| marks.mark(&self.service_name))
            {
                Some(Err(reason)) => {
                    error!(reason = %reason, "refusing a package: the high-water file cannot be read");
                    self.refuse_offer(offer, "high_water", reason, handled);
                    return;
                }
                Some(Ok(mark)) => mark,
                None => None,
            };
            if name != self.service_name {
                error!(
                    offered = %name, agent_type = %self.service_name,
                    "refusing a package for another Agent type"
                );
                let error = format!(
                    "this Agent is a {:?}; the Server offered a package for {name:?}",
                    self.service_name
                );
                self.refuse_offer(offer, "type", error, handled);
                return;
            }
            if !hivevm_release::version::is_semver(&available.version) {
                error!(offered = %available.version, "refusing a package whose version is not SemVer");
                let error = format!(
                    "the Server offered {name} {:?}, which is not SemVer — a package version is a \
                     SemVer 2.0.0 version, and no other is taken",
                    available.version
                );
                self.refuse_offer(offer, "version", error, handled);
                return;
            }
            if let Some(installed) = &self.installed_package {
                if hivevm_release::version::precedence(&available.version, &installed.version)
                    == Some(std::cmp::Ordering::Less)
                {
                    error!(
                        offered = %available.version, installed = %installed.version,
                        "refusing a package older than the one installed"
                    );
                    let error = format!(
                        "the Server offered {} {}, older than the {} installed — a downgrade is \
                         not taken",
                        name, available.version, installed.version
                    );
                    self.refuse_offer(offer, "downgrade", error, handled);
                    return;
                }
            }
            if let Some(mark) = mark.filter(|mark| {
                hivevm_release::version::precedence(&available.version, mark)
                    == Some(std::cmp::Ordering::Less)
            }) {
                error!(
                    offered = %available.version, mark = %mark,
                    "refusing a package below the high-water mark of its Agent type"
                );
                let error = format!(
                    "the Server offered {name} {}, below {mark}, the highest version this Client \
                     has installed for {name:?} — a downgrade is not taken",
                    available.version
                );
                self.refuse_offer(offer, "high_water", error, handled);
                return;
            }
            // The operator's floor stands beside the mark; the stricter one decides
            // (PKG-versions-high-water-mark-floor §18). Refused before anything is downloaded, and
            // reported as the package's own failure. An offer of what is installed is no install,
            // and is answered below as installed: what runs below the floor stays
            // (PKG-versions-high-water-mark-floor §19).
            if let Some(reason) = self
                .floor_refusal(&available.version)
                .filter(|_| !self.already_has(available))
            {
                error!(
                    offered = %available.version, reason = %reason,
                    "refusing a package below its floor"
                );
                self.refuse_below_floor(offer, &name, available, reason, handled);
                return;
            }
        }
        // A usable offer clears whatever the last unusable one complained about.
        self.offer_error.clear();
        self.offered_name = Some(name.clone());
        self.server_offered = Some((available.version.clone(), available.hash.clone()));
        if self.already_has(available) {
            self.package_status_owed = true;
            if self.probation.is_some() {
                // The version on probation itself: `Installing` until the commit, which echoes
                // the aggregate. Nothing is downloaded (CLT-self-update-one-lifecycle
                // §31, §32).
                // A self-update of another version that this run took before is no longer
                // offered: it is dropped, and the package reports the probation again.
                if let Some(dropped) = self.installing.take() {
                    self.downloading = None;
                    self.package_error.clear();
                    handled.dropped_self_update = Some(dropped.hash.clone());
                    info!(
                        version = %dropped.version,
                        "the Server offers the version on probation again; dropping the \
                         self-update it offered before"
                    );
                }
                if earlier.as_deref() != Some(offer.all_packages_hash.as_slice()) {
                    info!(
                        version = %available.version,
                        "offered the version on probation; Installing until it commits"
                    );
                }
                self.probation_echo = Some(offer.all_packages_hash.clone());
                return;
            }
            // Already running this package: in sync — echo the aggregate to end the offer.
            self.echoed_all_packages_hash = offer.all_packages_hash.clone();
            return;
        }
        let in_flight = self
            .installing
            .as_ref()
            .is_some_and(|d| d.hash == available.hash);
        if in_flight {
            return; // Already downloading/installing this exact package.
        }
        let Some(file) = &available.file else {
            warn!(package = %name, "package offer carries no downloadable file; ignoring");
            return;
        };
        let download = PackageDownload {
            name: name.clone(),
            version: available.version.clone(),
            hash: available.hash.clone(),
            download_url: file.download_url.clone(),
            content_hash: file.content_hash.clone(),
            signature: file.signature.clone(),
            // The Baseline asks the Agent to send these on the GET. This Server sends none; any a
            // Server does send go to its own origin alone (PKG-signed-packages-and-delivery).
            headers: file
                .headers
                .as_ref()
                .map(|headers| {
                    headers
                        .headers
                        .iter()
                        .map(|header| (header.key.clone(), header.value.clone()))
                        .collect()
                })
                .unwrap_or_default(),
        };
        info!(package = %name, version = %available.version, "package offered; installing");
        self.installing = Some(download.clone());
        self.package_error.clear();
        self.package_status_owed = true;
        handled.send_report = true;
        handled.package_download = Some(download);
    }

    /// Begins an uninstall where a Supervisor is offered a set without its package and has one
    /// installed (PKG-uninstall-explicit-until-put-back §8 and §11): the package reports
    /// `Uninstalling`, with the version and hash it had and nothing offered, and the process
    /// adapter is asked to delete it. The aggregate is echoed once the uninstall ends. The same
    /// offer again, while the uninstall runs or after it failed, begins none. The Client's own
    /// Agent, and a Supervisor with nothing installed, begin none
    /// (PKG-uninstall-explicit-until-put-back §14).
    ///
    /// Returns whether an uninstall runs or failed for this offer, so the offer is not echoed
    /// here.
    fn begins_uninstall(&mut self, handled: &mut Handled) -> bool {
        if !self.managed || self.expected_package.is_some() {
            return false;
        }
        if self.uninstalling {
            return true;
        }
        if !self.uninstall_error.is_empty()
            && self.echoed_all_packages_hash == self.offered_all_packages_hash
        {
            return true;
        }
        // A package still on its way is uninstalled too: what the process adapter has of it by
        // then goes, and a download that ends later installs nothing.
        if self.installed_package.is_none() && self.installing.is_none() {
            return false;
        }
        info!(supervisor = %self.instance_name, "offered a set without its package; uninstalling it");
        self.uninstalling = true;
        self.uninstall_error.clear();
        self.installing = None;
        self.downloading = None;
        self.server_offered = None;
        self.package_error.clear();
        self.offer_error.clear();
        self.package_status_owed = true;
        handled.package_removal = true;
        handled.send_report = true;
        true
    }

    /// Refuses an offer this Agent cannot act on, and says why: nothing is left installing, the
    /// reason is reported as the offer's own error, and the aggregate is echoed at once so the
    /// Server stops re-offering it — a refusal is a report, not a loop.
    fn refuse_offer(
        &mut self,
        offer: &hivevm_opamp::proto::PackagesAvailable,
        check: &str,
        error: String,
        handled: &mut Handled,
    ) {
        let (name, version) = offer
            .packages
            .iter()
            .find(|(_, available)| available.r#type != PackageType::Addon as i32)
            .map_or(("", ""), |(name, available)| {
                (name.as_str(), available.version.as_str())
            });
        self.record_refusal(check, name, version, &error);
        self.installing = None;
        self.offer_error = error;
        self.echoed_all_packages_hash = offer.all_packages_hash.clone();
        self.package_status_owed = true;
        handled.send_report = true;
        handled.refused_offer = true;
    }

    /// Refuses an offer below the floor (PKG-versions-high-water-mark-floor §18) as a failure of
    /// the package it names:
    /// `InstallFailed`, with `reason` naming the version and the floor, the offered version and
    /// hash reported beside it, and the aggregate echoed at once so the Server stops re-offering.
    fn refuse_below_floor(
        &mut self,
        offer: &hivevm_opamp::proto::PackagesAvailable,
        name: &str,
        available: &PackageAvailable,
        reason: String,
        handled: &mut Handled,
    ) {
        self.record_refusal("floor", name, &available.version, &reason);
        self.installing = None;
        self.downloading = None;
        self.offer_error.clear();
        self.offered_name = Some(name.to_string());
        self.server_offered = Some((available.version.clone(), available.hash.clone()));
        self.package_error = reason;
        self.echoed_all_packages_hash = offer.all_packages_hash.clone();
        self.package_status_owed = true;
        handled.send_report = true;
        handled.refused_offer = true;
    }

    /// Puts a refused offer on the audit record (SEC-audit-records-chained §18).
    fn record_refusal(&self, check: &str, package: &str, version: &str, reason: &str) {
        if let Some(audit) = &self.audit {
            audit.package_refused(self.audited_agent(), check, package, version, reason);
        }
    }

    /// The Agent an entry of the audit record names: a Supervisor by its name, `None` for the
    /// Client's own Agent.
    pub(super) fn audited_agent(&self) -> Option<&str> {
        self.managed.then_some(self.instance_name.as_str())
    }

    /// See [`AgentState::floor_refusal`].
    fn floor_refusal(&self, version: &str) -> Option<String> {
        if self.expected_package.is_some() {
            return None;
        }
        let floors = self.floors.as_ref()?;
        match floors.floor(&self.service_name) {
            Err(reason) => Some(reason),
            Ok(Some(floor))
                if hivevm_release::version::precedence(version, &floor)
                    == Some(std::cmp::Ordering::Less) =>
            {
                Some(format!(
                    "the Server offered {name} {version}, below {floor}, the floor the operator \
                     signed for {name:?} — no package below it is taken",
                    name = self.service_name
                ))
            }
            Ok(_) => None,
        }
    }

    /// What the health says while the installed version lies below its type's floor
    /// (PKG-versions-high-water-mark-floor §19), naming both; empty otherwise, and for the Client's
    /// own Agent.
    pub(super) fn floor_note(&self) -> String {
        let (Some(installed), Some(floors), true) =
            (&self.installed_package, &self.floors, self.managed)
        else {
            return String::new();
        };
        match floors.floor(&self.service_name) {
            Ok(Some(floor))
                if hivevm_release::version::precedence(&installed.version, &floor)
                    == Some(std::cmp::Ordering::Less) =>
            {
                format!(
                    "runs {} {}, below {floor}, the floor the operator signed for it — it keeps \
                     running, and the next offer at or above the floor is taken",
                    self.service_name, installed.version
                )
            }
            _ => String::new(),
        }
    }

    /// Whether this offer is what the Agent already has, so the offer ends with an echo rather
    /// than a download.
    ///
    /// For the package that carries the Client itself (CLT-self-update-one-lifecycle,
    /// CLT-installed-service-and-layout) that question is answered by the version *this process
    /// runs*: what a program reports about itself outranks what a record says was once installed
    /// here (SRV-deployments-and-pinned-rollouts). The record's hash would otherwise end an offer
    /// of the very bytes this host is not running: a state directory that outlived its binary
    /// claims a version, the Server offers it again, and the claim is what swallows the offer.
    ///
    /// A Supervisor has no such answer — the Managed Process's version is the process's own, and a
    /// package numbers it in whatever space the operator chose — so there the installed hash stays
    /// the test: the same bytes are the same package.
    fn already_has(&self, available: &PackageAvailable) -> bool {
        if self.expected_package.is_some() {
            return hivevm_release::version::same_release(
                fleet_core::version::current(),
                &available.version,
            );
        }
        self.installed_package
            .as_ref()
            .map(|p| hex::decode(&p.hash_hex).unwrap_or_default())
            .as_deref()
            == Some(available.hash.as_slice())
    }
}

/// One offered package the transport must download, verify, and hand to the Supervisor. Built by
/// the Agent state machine from a `PackageAvailable`; the raw fields it needs travel here.
#[derive(Clone, PartialEq, Eq)]
pub struct PackageDownload {
    pub name: String,
    pub version: String,
    /// The package hash the reported status refers to.
    pub hash: Vec<u8>,
    /// The `download_url` from the offer — absolute, or a path resolved against the endpoint.
    pub download_url: String,
    /// The expected SHA-256 of the artifact.
    pub content_hash: Vec<u8>,
    /// The Ed25519 signature over the artifact; empty means unsigned.
    pub signature: Vec<u8>,
    /// The headers the offer says this download needs, sent only to this Client's own Server
    /// origin (PKG-signed-packages-and-delivery). The Baseline: *"The Agent SHOULD include the HTTP
    /// headers provided in the headers field for the GET request."*
    ///
    /// Raw pairs rather than the wire type, like every other field here: what the download needs is
    /// a name and a value, not a protobuf message.
    pub headers: Vec<(String, String)>,
}

/// Written by hand rather than derived, because a header value is a credential.
///
/// This struct travels inside `Handled`, which derives `Debug`; a single `debug!(?handled)` added
/// later would otherwise put a download credential in the log file that
/// CLT-installed-service-and-layout writes to disk in service mode. Keys are printed — they are
/// what a diagnosis needs — and values never are.
impl std::fmt::Debug for PackageDownload {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackageDownload")
            .field("name", &self.name)
            .field("version", &self.version)
            .field("hash", &self.hash)
            .field("download_url", &self.download_url)
            .field("content_hash", &self.content_hash)
            .field("signature", &self.signature)
            .field(
                "headers",
                &self
                    .headers
                    .iter()
                    .map(|(key, _)| format!("{key}: <redacted>"))
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}
