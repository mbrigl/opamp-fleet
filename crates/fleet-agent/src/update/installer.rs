//! The Client replacing its own binary on the CLT-accounts-network-and-sysusers version directories (CLT-self-update-commits-with-supervisors): the
//! [`SelfUpdater`] adapter and the start-up check of the process that comes after it.
//!
//! Updating a Managed Process is done by a Supervisor that outlives it (PKG-signed-packages-and-delivery): stop, swap,
//! restart, watch, roll back. Nothing here outlives anything — the process that installs the
//! package is the process that has to exit for the install to take effect. So the work is split
//! across the restart, and this module owns both halves:
//!
//! **Before.** [`install`] stages the new version *beside* the running one in the CLT-accounts-network-and-sysusers layout,
//! proves it by running it (`client self-check`), records an [`UpdateMarker`], and moves the
//! `current` pointer. Nothing is overwritten, so the version being replaced is still on disk and
//! the rollback is a pointer move rather than a download.
//!
//! **After.** [`on_start`] runs before anything else in a fresh process. It finds the marker the
//! previous process left, counts the attempt, and either lets the run proceed on probation — until
//! [`commit`] declares the new version good — or gives up and points `current` back. A run on
//! probation that no reply commits within the deadline from the switch gives up the same way
//! (CLT-self-update-deadline-names-cause).
//!
//! **Once more.** A rollback that the previous version reports leaves an [`UpdateRetry`] in the
//! state directory. After `[packages] rollback_retry_secs` the run withdraws the echo of that offer
//! once, through [`watch_retry`], so the Server offers it one more time
//! (CLT-self-update-marker-marks-retry).
//!
//! The probe and the counter cover different failures and neither covers both. A binary that
//! cannot exec at all never reaches [`on_start`] to count anything, which is why it is proved
//! before the pointer moves; a binary that starts and then will not stay up cannot be caught by a
//! probe that only watched it print a line, which is why the counter exists.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use super::{RetryWatch, SelfInstall, SelfUpdater, SELF_CHECK_TOKEN};
use crate::install;
use crate::service::layout::{self, HeldLayout, Layout, BINARY_FILENAME};
use crate::supervisor::ports::PackageFloors;

/// The file [`install`] leaves for the next process to find, in the Client's state directory —
/// which survives the version switch because it is outside `versions/`.
const MARKER_FILE: &str = "update-marker.json";

/// How many starts a new version gets to [`commit`] itself before it is rolled back.
///
/// Each attempt costs the service manager's restart delay, so this is a handful of seconds of
/// crash-looping and not more. One would be too few — a host under load can lose a start to
/// something unrelated to the new binary — and many would leave a fleet crash-looping on a broken
/// version for minutes while it counted.
const MAX_ATTEMPTS: u32 = 3;

/// What the process that switched the pointer tells the one that comes after it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateMarker {
    /// The version directory that was current before the switch — where a rollback points back.
    pub previous_dir: PathBuf,
    /// The version directory now current.
    pub new_dir: PathBuf,
    /// The version the new directory holds, as the Server offered it.
    pub version: String,
    /// The offered package hash, hex-encoded: the status reported after the restart has to name
    /// the package it is about, and the Agent state machine is gone by then.
    pub package_hash_hex: String,
    /// The aggregate of the offer the package came in (`all_packages_hash`), hex-encoded: the
    /// process that reports the terminal status echoes it (CLT-self-update-commits-with-supervisors §10), and
    /// it never saw the offer. Without it a version rolled back is offered the failed one again,
    /// installs it again, and the host loops. Absent in a marker an older Client wrote.
    #[serde(default)]
    pub all_packages_hash_hex: String,
    /// How many times a process has started and found this marker.
    pub attempts: u32,
    /// When the installing run moved `current`, in Unix seconds: the probation deadline counts
    /// from here across every restart (CLT-self-update-deadline-names-cause §2). Absent in a marker
    /// an older Client wrote; the first start that finds it so writes its own time.
    #[serde(default)]
    pub switched_at: Option<u64>,
    /// The `[[supervisor]]` blocks whose Agent reported healthy at the switch: each must report
    /// healthy again before the new version commits, unless it has left the set
    /// (CLT-self-update-commits-with-supervisors §7, §9). Absent in a marker an older Client
    /// wrote, which names none: the Server's reply alone commits it.
    #[serde(default)]
    pub supervisors: Vec<String>,
    /// Whether the Server has replied to a run of this version on probation
    /// (CLT-self-update-deadline-names-cause §5). Absent in a marker an older Client wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replied: bool,
    /// The named Supervisors that were not healthy again when the run last looked: once the
    /// deadline has passed, those it rolled back for (CLT-self-update-deadline-names-cause §5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unhealthy: Vec<String>,
    /// Why this version is rolled back, written before `current` moves back: a start after a crash
    /// in between still reports the rollback and its cause, and the retry it earns
    /// (CLT-self-update-deadline-names-cause §5, CLT-self-update-marker-marks-retry §2). Absent
    /// until a rollback is decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_back: Option<String>,
    /// Whether this run is the retry of an offer that rolled back once: a rollback of it is final
    /// whether or not `update-retry.json` still exists (CLT-self-update-marker-marks-retry §5,
    /// §7). Absent in a marker an older Client wrote, which is no retry
    /// (CLT-self-update-marker-marks-retry §8).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retry: bool,
    /// The trace the install belongs to, and the span inside it that staged this version
    /// (CLT-agent-reports-and-measures §21) — hex, as OpenTelemetry writes them.
    ///
    /// **Why a telemetry field is in an operational file.** The install necessarily completes in a
    /// different process than the one that started it, so the span that staged the version is gone
    /// before the commit or the rollback happens. Without these two ids the trace ends one line
    /// before the part it exists to explain. The marker is the only thing that crosses that
    /// boundary, so it is what carries them.
    ///
    /// Absent in a marker an older Client wrote, and absent whenever no destination was offered —
    /// the update proceeds either way, and the following process simply opens its own trace.
    #[serde(default)]
    pub trace: Option<TraceRef>,
}

impl UpdateMarker {
    /// The marker of a switch from `previous_dir` to `new_dir`, written now: no attempt counted
    /// yet, the switch time, the Supervisors `healthy` at the switch
    /// (CLT-self-update-commits-with-supervisors §7), and the trace of the install, if any. It is
    /// marked as the retry when the retry recorded in `state_dir` is spent and names its offer's
    /// aggregate (CLT-self-update-marker-marks-retry §7).
    #[must_use]
    pub fn at_switch(
        state_dir: &Path,
        previous_dir: PathBuf,
        new_dir: PathBuf,
        version: &str,
        package_hash: &[u8],
        all_packages_hash: &[u8],
        healthy: &[String],
    ) -> Self {
        let all_packages_hash_hex = hex::encode(all_packages_hash);
        let retry = load_retry(state_dir).is_some_and(|retry| {
            retry.spent && retry.all_packages_hash_hex == all_packages_hash_hex
        });
        UpdateMarker {
            previous_dir,
            new_dir,
            version: version.to_string(),
            package_hash_hex: hex::encode(package_hash),
            all_packages_hash_hex,
            attempts: 0,
            switched_at: Some(unix_now()),
            supervisors: healthy.to_vec(),
            replied: false,
            unhealthy: Vec::new(),
            rolling_back: None,
            retry,
            trace: crate::telemetry::current_trace()
                .map(|(trace_id, span_id)| TraceRef { trace_id, span_id }),
        }
    }

    /// How long is left at `now` until the deadline `deadline` from the switch passes; zero once it
    /// has (CLT-self-update-deadline-names-cause §4). A marker without a switch time has the whole
    /// deadline left. A clock stepped back gives no more than the whole deadline.
    #[must_use]
    pub fn deadline_left(&self, deadline: Duration, now: u64) -> Duration {
        let Some(switched_at) = self.switched_at else {
            return deadline;
        };
        let ends = switched_at.saturating_add(deadline.as_secs());
        Duration::from_secs(ends.saturating_sub(now)).min(deadline)
    }
}

/// The wall clock in Unix seconds, as the marker records the switch.
#[must_use]
pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// Why a version on probation rolled back at its deadline, as the previous version reports it
/// (CLT-self-update-deadline-names-cause §5): the Supervisors the marker records once a reply has
/// come, the Server otherwise. A reply with no Supervisor recorded down names the Server too: the
/// run that rolled back had no reply of its own.
fn past_deadline(marker: &UpdateMarker, deadline: Duration) -> String {
    let secs = deadline.as_secs();
    if marker.replied && !marker.unhealthy.is_empty() {
        format!(
            "the new version {} reached the Server, but its Supervisors {} were not healthy again \
             within {secs} s",
            marker.version,
            marker.unhealthy.join(", ")
        )
    } else {
        format!(
            "the new version {} did not reach the Server within {secs} s",
            marker.version
        )
    }
}

/// The two ids that name a span in a trace, as [`UpdateMarker`] carries them across the restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceRef {
    pub trace_id: String,
    pub span_id: String,
}

/// What [`on_start`] found, and what the run should therefore do.
#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    /// No update in flight; an ordinary run.
    Ordinary,
    /// This process is the new version on probation. It must [`commit`] once it is up.
    OnProbation(Box<UpdateMarker>),
    /// The new version used up its attempts. `current` has been pointed back and this process
    /// must exit so the manager starts the version it now names.
    RolledBack(Box<UpdateMarker>),
    /// An update finished and the outcome is owed to the Server — either the new version
    /// committing, or the old one reporting why it is back.
    Outcome(Box<UpdateOutcome>),
}

/// The terminal status a restarted Client owes the Server (CLT-self-update-commits-with-supervisors): the install necessarily
/// completes in a different process than the one that started it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateOutcome {
    pub version: String,
    pub package_hash_hex: String,
    /// The aggregate of the offer, as [`UpdateMarker::all_packages_hash_hex`] carries it to here.
    #[serde(default)]
    pub all_packages_hash_hex: String,
    /// `None` is `Installed`; `Some(reason)` is `InstallFailed`.
    pub error: Option<String>,
    /// Whether the failure was a rollback: the new version took over and did not stay up. Read by
    /// the process that reports the outcome, which counts it (CLT-agent-reports-and-measures §15);
    /// an outcome an older version wrote has none, and counts as a failure.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rolled_back: bool,
    /// Whether the run that failed was the retry, as [`UpdateMarker::retry`] carries it to here.
    /// Absent in an outcome an older version wrote, which is no retry.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retry: bool,
}

impl UpdateOutcome {
    /// Whether this is the outcome the update `marker` describes ended in. Every start reports
    /// and clears a stored outcome, and an offer of the version a run already runs installs
    /// nothing, so a marker beside its own outcome is one a stopped run left.
    fn ends(&self, marker: &UpdateMarker) -> bool {
        self.version == marker.version
            && self.package_hash_hex == marker.package_hash_hex
            && self.all_packages_hash_hex == marker.all_packages_hash_hex
    }

    /// How the update ended, as the process that reports it counts it. A commit is counted by the
    /// version that committed itself, so an `Installed` outcome counts nothing here.
    #[must_use]
    pub fn failure(&self) -> Option<crate::telemetry::UpdateResult> {
        self.error.as_ref().map(|_| {
            if self.rolled_back {
                crate::telemetry::UpdateResult::RolledBack
            } else {
                crate::telemetry::UpdateResult::Failed
            }
        })
    }
}

/// The span in which the process that came up after the restart finishes what a previous process
/// started — a continuation of that install's trace when the marker carries one (CLT-agent-reports-and-measures §21),
/// and an ordinary root span when it does not.
fn continued(marker: &UpdateMarker, span: tracing::Span) -> tracing::Span {
    if let Some(trace) = &marker.trace {
        crate::telemetry::continue_trace(&span, &trace.trace_id, &trace.span_id);
    }
    span
}

fn marker_path(state_dir: &Path) -> PathBuf {
    state_dir.join(MARKER_FILE)
}

fn load_marker(state_dir: &Path) -> Option<UpdateMarker> {
    let text = std::fs::read_to_string(marker_path(state_dir)).ok()?;
    match serde_json::from_str(&text) {
        Ok(marker) => Some(marker),
        Err(e) => {
            // A marker we cannot read is worse than none: it would keep a Client on probation
            // forever. Drop it and carry on with whatever is current.
            warn!(error = %e, "the update marker is unreadable; ignoring it");
            let _ = std::fs::remove_file(marker_path(state_dir));
            None
        }
    }
}

fn store_marker(state_dir: &Path, marker: &UpdateMarker) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(marker).expect("an UpdateMarker serializes");
    // Owner-only, as every file of the Client's in a state directory the process account's group
    // may pass through (CLT-accounts-network-and-sysusers §21).
    crate::storage::write_private(&marker_path(state_dir), &json)
        .map_err(|e| format!("cannot write the update marker: {e}"))
}

/// The [`SelfUpdater`] on this host (CLT-self-update-commits-with-supervisors): the state directory the marker lives in, the key
/// that opens an encrypted archive, the marker this process commits if it is itself a freshly
/// installed version, the deadline that marker has to be committed within
/// (CLT-self-update-deadline-names-cause), and the floors its own Agent type is held to
/// (PKG-versions-high-water-mark-floor §21).
pub struct Installer {
    state_dir: PathBuf,
    archive_key: Option<crate::locked::Locked<String>>,
    probation: Option<UpdateMarker>,
    probation_deadline: Duration,
    floors: Option<(String, std::sync::Arc<dyn PackageFloors>)>,
}

impl Installer {
    #[must_use]
    pub fn new(
        state_dir: PathBuf,
        archive_key: Option<crate::locked::Locked<String>>,
        probation: Option<UpdateMarker>,
        probation_deadline: Duration,
    ) -> Self {
        Installer {
            state_dir,
            archive_key,
            probation,
            probation_deadline,
            floors: None,
        }
    }

    /// Holds every offered version to the floor `floors` keeps for `agent_type`, this Client's own
    /// Agent type (PKG-versions-high-water-mark-floor §21).
    #[must_use]
    pub fn with_floors(
        mut self,
        agent_type: impl Into<String>,
        floors: std::sync::Arc<dyn PackageFloors>,
    ) -> Self {
        self.floors = Some((agent_type.into(), floors));
        self
    }
}

impl SelfUpdater for Installer {
    fn install(
        &self,
        staged: &Path,
        version: &str,
        hash: &[u8],
        all_packages_hash: &[u8],
        healthy: &[String],
    ) -> Result<SelfInstall, String> {
        let floor = match &self.floors {
            Some((agent_type, floors)) => floors.floor(agent_type),
            None => Ok(None),
        };
        let installed = install(
            &self.state_dir,
            staged,
            version,
            hash,
            all_packages_hash,
            healthy,
            self.archive_key.as_deref().map(String::as_str),
            floor,
        );
        // Whatever the outcome, the staged artifact has served its purpose.
        let _ = std::fs::remove_file(staged);
        installed
    }

    fn named_supervisors(&self) -> &[String] {
        self.probation
            .as_ref()
            .map_or(&[], |marker| marker.supervisors.as_slice())
    }

    fn commit_probation(&mut self) {
        if let Some(marker) = self.probation.take() {
            commit(&self.state_dir, &marker);
        }
    }

    fn record_probation(&mut self, replied: bool, unhealthy: &[String]) {
        if let Some(marker) = &mut self.probation {
            if let Err(e) = record_probation(&self.state_dir, marker, replied, unhealthy) {
                warn!(error = %e, "cannot record the state of the Client's probation");
            }
        }
    }

    fn roll_back_probation(&mut self) {
        if let Some(marker) = self.probation.take() {
            if let Err(e) =
                roll_back_past_deadline(&self.state_dir, &marker, self.probation_deadline)
            {
                warn!(error = %e, "cannot roll the Client back at the probation deadline");
            }
        }
    }

    fn discard(&self, staged: &Path) {
        let _ = std::fs::remove_file(staged);
    }

    fn spend_retry(&mut self) -> bool {
        spend_retry(&self.state_dir)
    }

    fn end_retry(&mut self) {
        clear_retry(&self.state_dir);
    }

    fn record_echo(&mut self, aggregate: &[u8]) {
        store_echo(&self.state_dir, aggregate);
    }

    fn end_echo(&mut self) {
        clear_echo(&self.state_dir);
    }
}

/// Installs a verified artifact as a new version of *this Client* and points `current` at it
/// (CLT-self-update-commits-with-supervisors).
///
/// `healthy` names the Supervisors whose Agent reported healthy at the switch, for the marker
/// (CLT-self-update-commits-with-supervisors §7).
///
/// `floor` is what the floors say of this Client's own Agent type (PKG-versions-high-water-mark-floor §21): its floor,
/// none, or why the floors cannot be read.
///
/// # Errors
/// Returns an error — with the previous version still current and still running — when the
/// offered version is not SemVer, orders below the running build or below `floor`, or `floor` is
/// unreadable; when this executable is not in an CLT-accounts-network-and-sysusers layout; when the artifact cannot be
/// staged; or when the staged binary does not answer for itself.
// Each argument is one fact of the offer or of the host; a struct would only rename them.
#[allow(clippy::too_many_arguments)]
pub fn install(
    state_dir: &Path,
    artifact: &Path,
    version: &str,
    package_hash: &[u8],
    all_packages_hash: &[u8],
    healthy: &[String],
    archive_key: Option<&str>,
    floor: Result<Option<String>, String>,
) -> Result<SelfInstall, String> {
    // The version is Server-controlled and becomes an on-disk directory name below (CLT-accounts-network-and-sysusers).
    // Refuse anything that is not a well-formed version *before* it names a path: a value carrying
    // `..` or a separator would otherwise stage the (hash-verified) binary outside `versions/` and
    // repoint `current` at it — an escape the content hash and signature never cover, because they
    // sign the bytes, not the destination. The probe's own version check (OPS-cargo-decides-product-version) is too late; it
    // runs only after the artifact is already staged on disk.
    //
    // A Package version is SemVer (PKG-versions-high-water-mark-floor §2), which is held to the same identifier set.
    if !fleet_core::version::is_semver(version) {
        return Err(refused(
            state_dir,
            version,
            "version",
            format!(
                "the offered version {version:?} is not a valid version — a package version is a \
                 SemVer 2.0.0 version; refusing to self-update"
            ),
        ));
    }

    // Refuse a downgrade. An offer for an older release than the one running — even a genuinely
    // signed one — is how a compromised Server pushes a build with a known vulnerability back onto a
    // fleet; the Ed25519 signature covers the Agent type, the version and the hash (PKG-signed-packages-and-delivery), which
    // ties an artifact to its own version but says nothing of how that version orders against the
    // running one, so an old release stays validly signed forever. A rebuild of the same release
    // (Equal) and any newer one still install. Rollback to the *previous* version is a separate
    // mechanism — the crash-loop pointer move ([`on_start`]) — not a Server-offered older version.
    let running = fleet_core::version::current();
    if fleet_core::version::precedence(version, running) == Some(std::cmp::Ordering::Less) {
        return Err(refused(
            state_dir,
            version,
            "downgrade",
            format!(
                "the offered version {version:?} is older than the running {running:?}; \
                 refusing to downgrade"
            ),
        ));
    }
    // The higher of the running build and the floor the operator signed for this Client's own
    // Agent type is its floor (PKG-versions-high-water-mark-floor §21). The running build is held to above; an old
    // build numbered above it is held to the signed floor here.
    let floor = floor.map_err(|e| refused(state_dir, version, "floor", e))?;
    if let Some(floor) = floor.filter(|floor| {
        fleet_core::version::precedence(version, floor) == Some(std::cmp::Ordering::Less)
    }) {
        return Err(refused(
            state_dir,
            version,
            "floor",
            format!(
                "the offered version {version:?} is below {floor}, the floor the operator signed \
                 for this Client's Agent type; refusing to self-update"
            ),
        ));
    }
    stage_and_switch(
        state_dir,
        artifact,
        version,
        package_hash,
        all_packages_hash,
        healthy,
        archive_key,
    )
    .inspect_err(|e| {
        crate::audit::record(
            state_dir,
            crate::audit::Entry::new("self_update.failed", "failed")
                .text("version", version)
                .text("reason", e),
        );
    })
}

/// Records the refusal of the offered `version` by `check`, and hands `reason` back
/// (SEC-client-audit-record-chained §1).
fn refused(state_dir: &Path, version: &str, check: &str, reason: String) -> String {
    crate::audit::record(
        state_dir,
        crate::audit::Entry::new("package.refused", "refused")
            .text("check", check)
            .text("version", version)
            .text("reason", &reason),
    );
    reason
}

/// The part of [`install`] past its checks: stages, proves and switches to the offered version.
fn stage_and_switch(
    state_dir: &Path,
    artifact: &Path,
    version: &str,
    package_hash: &[u8],
    all_packages_hash: &[u8],
    healthy: &[String],
    archive_key: Option<&str>,
) -> Result<SelfInstall, String> {
    let exe = layout::running_exe()?;
    // Outside the versioned layout there is no pointer to switch and no previous version to go
    // back to — a `cargo run` build, or a binary an operator dropped somewhere by hand.
    let (layout, running_dir) = Layout::enclosing(&exe).ok_or_else(|| {
        format!(
            "this Client does not run from a versioned install layout ({}); \
             self-update needs `supervisor service install`",
            exe.display()
        )
    })?;

    let versions = layout.versions_dir();
    let name = layout::version_dir_name(version);
    let new_dir = layout.version_dir(&name);
    // Defence in depth: whatever the name derived to, it must be a direct child of `versions/`. The
    // version check above already blocks the known escapes; this keeps the path guarantee from
    // resting on that parsing staying correct in the future.
    if new_dir.parent() != Some(versions.as_path()) {
        return Err(format!(
            "the offered version {version:?} does not map to a directory under {}",
            versions.display()
        ));
    }
    if new_dir == running_dir {
        // Not a failure: this *is* the version the Server wants installed. It reaches here every
        // time a freshly updated Client is offered the package it just installed, which is the
        // ordinary course of events and not something to report as broken.
        info!(version = %version, "the offered version is the one already running");
        return Ok(SelfInstall::AlreadyRunning);
    }
    // The update's own span (CLT-agent-reports-and-measures). It sits under the install that downloaded the artifact
    // when there is one, which there always is today — this is only ever reached from a package
    // offer — and it is the span the *next* process continues from.
    //
    // No status is recorded on it: this process does not learn the outcome. Staging and restarting
    // is all it does, and claiming success here would call an update good before the version it
    // installed has started once. The `info!` below is the event that says where it got to.
    let update = tracing::info_span!("self.update", version = %version).entered();
    // Held from the staging to the move of `current` (CLT-layout-root-held-on-windows): both go
    // through this one handle, and a root that cannot be held stages nothing.
    let held = layout.hold()?;
    {
        let _stage = tracing::info_span!("stage", dir = %new_dir.display()).entered();
        stage(&held, &name, artifact, version, archive_key)?;
    }

    // Prove it before anything points at it.
    {
        let _probe = tracing::info_span!("probe").entered();
        probe(&new_dir.join(BINARY_FILENAME), version)?;
    }

    let marker = UpdateMarker::at_switch(
        state_dir,
        running_dir,
        new_dir.clone(),
        version,
        package_hash,
        all_packages_hash,
        healthy,
    );
    switch(state_dir, &held, &marker)?;
    crate::audit::record(
        state_dir,
        crate::audit::Entry::new("self_update.staged", "staged").text("version", version),
    );
    info!(version = %version, dir = %new_dir.display(), "staged a new Client version; restarting into it");
    drop(update);
    Ok(SelfInstall::Staged)
}

/// Writes `marker` and then points `current` of `layout` at the version it names
/// (CLT-self-update-commits-with-supervisors §7).
///
/// The marker is written *before* the switch: a crash between the two leaves a marker naming a
/// switch that did not happen, which the next start resolves by pointing at what it names.
fn switch(state_dir: &Path, held: &HeldLayout, marker: &UpdateMarker) -> Result<(), String> {
    store_marker(state_dir, marker)?;
    held.set_current(&marker.new_dir)
}

/// Unpacks the artifact into the version directory `name` as this platform's binary and writes the
/// CLT-accounts-network-and-sysusers manifest, creating the directory beneath the held root
/// (CLT-layout-root-held-on-windows).
fn stage(
    held: &HeldLayout,
    name: &str,
    artifact: &Path,
    version: &str,
    archive_key: Option<&str>,
) -> Result<(), String> {
    let staged = held.version_dir(name)?;
    let binary = staged.path().join(BINARY_FILENAME);
    // The artifact is the program or an archive holding it (PKG-signed-packages-and-delivery) — the same shapes a Managed
    // Process's package comes in, which is why the unpacking is shared with the Supervisor's swap.
    install::write_program(artifact, &binary, BINARY_FILENAME, archive_key)?;

    let bytes =
        std::fs::read(&binary).map_err(|e| format!("cannot read {}: {e}", binary.display()))?;
    layout::write_manifest(
        &staged,
        "a self-update",
        version,
        &hex::encode(Sha256::digest(&bytes)),
    )
    .map_err(|e| format!("cannot write the manifest: {e}"))
}

/// Runs `<binary> self-check`, retrying briefly past `ETXTBSY`
/// ([`install::is_text_file_busy`] states why).
///
/// The loop stays here rather than being shared with the Supervisor's: that one drives a
/// `tokio::process` spawn and this one a blocking `std::process` run, and the only thing they would
/// have in common after being generalised over both is the predicate and the two constants they
/// already share.
fn run_self_check(binary: &Path) -> std::io::Result<std::process::Output> {
    let mut attempt = 0;
    loop {
        match std::process::Command::new(binary)
            .arg("self-check")
            .output()
        {
            Err(e) if install::is_text_file_busy(&e) && attempt < install::BUSY_RETRIES => {
                attempt += 1;
                warn!(
                    binary = %binary.display(), attempt,
                    "the staged binary is momentarily busy; retrying the self-check"
                );
                std::thread::sleep(install::BUSY_DELAY);
            }
            other => return other,
        }
    }
}

/// Runs the staged binary and requires it to answer for itself at the expected version.
fn probe(binary: &Path, expected_version: &str) -> Result<(), String> {
    let output = run_self_check(binary)
        .map_err(|e| format!("the staged binary {} does not run: {e}", binary.display()))?;
    if !output.status.success() {
        return Err(format!(
            "the staged binary answered the self-check with {}",
            output.status
        ));
    }
    let answer = String::from_utf8_lossy(&output.stdout);
    let Some(reported) = answer
        .lines()
        .find_map(|line| line.trim().strip_prefix(SELF_CHECK_TOKEN))
    else {
        return Err(
            "the staged binary is not an OpAMP Fleet Client: it did not answer the self-check"
                .to_string(),
        );
    };
    let reported = reported.trim();
    // The commit the binary was built from is provenance, not identity (OPS-cargo-decides-product-version): it is the one
    // part of the string an operator neither knows nor can type when uploading a release, and
    // SemVer itself says metadata is ignored when versions are compared. The pre-release is *not*
    // dropped — a `-dev` build is not the release it heads for, and this is the last gate that can
    // say so before a fleet installs one. A value that is not a version at all matches nothing.
    if !fleet_core::version::same_release(reported, expected_version) {
        return Err(format!(
            "the staged binary reports version {reported:?}, but the package offered \
             {expected_version:?}"
        ));
    }
    Ok(())
}

/// What this process should do about an update in flight — called once, before the daemon body.
/// `deadline` is how long a version on probation has from the switch
/// (CLT-self-update-deadline-names-cause §1).
///
/// # Errors
/// Returns an error only when a rollback is needed and the pointer cannot be moved, which leaves
/// the host running a version its own marker says is failing.
pub fn on_start(state_dir: &Path, deadline: Duration) -> Result<Startup, String> {
    on_start_as(
        state_dir,
        &layout::running_exe()?,
        fleet_core::version::current(),
        deadline,
        unix_now(),
    )
}

/// [`on_start`] for the process running `exe` at `running_version`, at `now` in Unix seconds.
fn on_start_as(
    state_dir: &Path,
    exe: &Path,
    running_version: &str,
    deadline: Duration,
    now: u64,
) -> Result<Startup, String> {
    let Some(mut marker) = load_marker(state_dir) else {
        // Nothing in flight — but an outcome may still be owed from the run that finished one.
        return Ok(
            load_outcome(state_dir).map_or(Startup::Ordinary, |o| Startup::Outcome(o.into()))
        );
    };
    // A marker beside the outcome it ended in is left over: the run that finished the update
    // stopped after it stored the outcome. The outcome is reported, once.
    if let Some(outcome) = load_outcome(state_dir).filter(|outcome| outcome.ends(&marker)) {
        let _ = std::fs::remove_file(marker_path(state_dir));
        return Ok(Startup::Outcome(outcome.into()));
    }
    marker.attempts += 1;

    let running_dir = Layout::enclosing(exe).map(|(_, dir)| dir);
    let is_new_version = took_over(running_version, running_dir.as_deref(), &marker);

    if let Some(reason) = marker.rolling_back.clone() {
        // A rollback was decided, and the run that decided it stopped before it finished.
        if is_new_version {
            // `current` may still name this version: the rollback is done again.
            roll_back(state_dir, exe, &marker, reason)?;
            return Ok(Startup::RolledBack(marker.into()));
        }
        warn!(
            reason,
            "a rollback of the Client was cut short; reporting it"
        );
        crate::audit::record(
            state_dir,
            crate::audit::Entry::new("self_update.rolled_back", "rolled_back")
                .text("version", &marker.version)
                .text("reason", &reason),
        );
        return Ok(Startup::Outcome(
            finish(state_dir, &marker, Some(reason), true).into(),
        ));
    }

    if !is_new_version {
        // We are the *old* version and the marker is still here: the switch never took effect, or
        // a rollback already pointed back at us. Either way the update did not happen.
        let reason = format!(
            "the new version {} did not take over; running {} from {} instead",
            marker.version,
            running_version,
            running_dir
                .as_deref()
                .unwrap_or(Path::new("an unknown directory"))
                .display()
        );
        warn!(reason, "a self-update did not take effect");
        // Counted as the rollback phase: nothing was rolled back *here*, but the operation ends the
        // way a rollback ends — the previous version running and the update reported failed — and
        // the trace is read for the outcome, not for which code path produced it.
        let span = continued(
            &marker,
            tracing::info_span!(
                "roll_back",
                version = %marker.version,
                otel.status_code = tracing::field::Empty,
                otel.status_description = tracing::field::Empty,
            ),
        );
        crate::telemetry::failed(&span, &reason);
        drop(span);
        crate::audit::record(
            state_dir,
            crate::audit::Entry::new("self_update.failed", "failed")
                .text("version", &marker.version)
                .text("reason", &reason),
        );
        return Ok(Startup::Outcome(
            finish(state_dir, &marker, Some(reason), false).into(),
        ));
    }

    // A marker an older Client wrote names no switch: the deadline counts from this start
    // (CLT-self-update-deadline-names-cause §2), and the store below keeps it for the next one.
    marker.switched_at.get_or_insert(now);

    if marker.attempts > MAX_ATTEMPTS {
        let reason = format!(
            "the new version {} did not stay up after {MAX_ATTEMPTS} attempts",
            marker.version
        );
        roll_back(state_dir, exe, &marker, reason)?;
        return Ok(Startup::RolledBack(marker.into()));
    }
    // A start past the deadline rolls back as a start past its attempts does
    // (CLT-self-update-deadline-names-cause §3).
    if marker.deadline_left(deadline, now).is_zero() {
        roll_back(state_dir, exe, &marker, past_deadline(&marker, deadline))?;
        return Ok(Startup::RolledBack(marker.into()));
    }

    store_marker(state_dir, &marker)?;
    info!(
        version = %marker.version,
        attempt = marker.attempts,
        "running a freshly installed Client version on probation"
    );
    Ok(Startup::OnProbation(marker.into()))
}

/// Points `current` back at the version before the one `marker` names, for `reason`, and records
/// the outcome the previous version reports: failed, counted as a rollback. The marker records
/// `reason` before the pointer moves, so a crash in between loses neither the cause nor the retry.
///
/// # Errors
/// Returns an error when `exe` is not in an install layout or the pointer cannot be moved.
fn roll_back(
    state_dir: &Path,
    exe: &Path,
    marker: &UpdateMarker,
    reason: String,
) -> Result<(), String> {
    warn!(reason, "rolling the Client back to its previous version");
    let span = continued(
        marker,
        tracing::info_span!(
            "roll_back",
            version = %marker.version,
            attempts = marker.attempts,
            otel.status_code = tracing::field::Empty,
            otel.status_description = tracing::field::Empty,
        ),
    );
    let _rolling = span.enter();
    let (layout, _) = Layout::enclosing(exe)
        .ok_or_else(|| format!("{} is not in an install layout", exe.display()))?;
    let mut marker = marker.clone();
    marker.rolling_back = Some(reason.clone());
    if let Err(e) = store_marker(state_dir, &marker) {
        // The rollback goes ahead: a version past its bar must not stay current for a record.
        warn!(error = %e, "cannot record the rollback in the update marker");
    }
    let marker = &marker;
    layout.set_current(&marker.previous_dir)?;
    crate::telemetry::failed(&span, &reason);
    crate::audit::record(
        state_dir,
        crate::audit::Entry::new("self_update.rolled_back", "rolled_back")
            .text("version", &marker.version)
            .text("reason", &reason),
    );
    finish(state_dir, marker, Some(reason), true);
    Ok(())
}

/// Waits out what is `left` of the deadline of this run on probation, and resolves when it passes
/// before a reply committed the version (CLT-self-update-deadline-names-cause §4). Once a reply has
/// committed it, it never resolves: the watch has ended.
pub async fn watch_deadline(watch: super::ProbationWatch, left: Duration) {
    tokio::time::sleep(left).await;
    if !watch.pass() {
        std::future::pending::<()>().await;
    }
}

/// Records in the marker of a run on probation that the Server replied, once `replied` says so,
/// and the named Supervisors `unhealthy` (CLT-self-update-deadline-names-cause §5). A reply stays
/// recorded across restarts. The marker is written only when what it records changes.
///
/// # Errors
/// Returns an error when the marker cannot be written.
fn record_probation(
    state_dir: &Path,
    marker: &mut UpdateMarker,
    replied: bool,
    unhealthy: &[String],
) -> Result<(), String> {
    let replied = marker.replied || replied;
    if marker.replied == replied && marker.unhealthy == unhealthy {
        return Ok(());
    }
    marker.replied = replied;
    marker.unhealthy = unhealthy.to_vec();
    store_marker(state_dir, marker)
}

/// Rolls a run on probation back whose deadline passed before a reply committed it: `current`
/// points at the previous version, and the outcome names the deadline
/// (CLT-self-update-deadline-names-cause §4, §5). The run then ends with the update's exit code.
///
/// # Errors
/// Returns an error when this executable is not in an install layout or the pointer cannot be
/// moved.
pub fn roll_back_past_deadline(
    state_dir: &Path,
    marker: &UpdateMarker,
    deadline: Duration,
) -> Result<(), String> {
    roll_back(
        state_dir,
        &layout::running_exe()?,
        marker,
        past_deadline(marker, deadline),
    )
}

/// Whether the process that came up is the update the marker describes — asked of the directory it
/// runs from **and** of the version it reports for itself.
///
/// The directory alone answers a slightly different question: which version was *pointed at*. On a
/// platform where the running path is the `current` pointer rather than the version behind it,
/// canonicalising it says where the pointer now leads, not which binary the service manager
/// actually started. A commit that trusted that would tell the Server a version this host does not
/// run — and the fleet then holds the package back over a claim the program itself denies, which is
/// the state SRV-deployments-and-pinned-rollouts is about. What a binary says about itself is the one thing no stale pointer
/// can fake, so both must agree; the build metadata does not take part (OPS-cargo-decides-product-version).
fn took_over(running_version: &str, running_dir: Option<&Path>, marker: &UpdateMarker) -> bool {
    fleet_core::version::same_release(running_version, &marker.version)
        && running_dir.is_some_and(|dir| {
            std::fs::canonicalize(dir).ok() == std::fs::canonicalize(&marker.new_dir).ok()
        })
}

/// Declares the version this process runs good: the marker goes, and the Server is owed
/// `Installed`. Called once the Client is up and has reached the Server.
pub fn commit(state_dir: &Path, marker: &UpdateMarker) {
    // The last phase of an install that began in a process that no longer exists (CLT-agent-reports-and-measures).
    let span = continued(
        marker,
        tracing::info_span!(
            "commit",
            version = %marker.version,
            otel.status_code = tracing::field::Empty,
            otel.status_description = tracing::field::Empty,
        ),
    );
    let _committing = span.enter();
    crate::telemetry::succeeded(&span);
    finish(state_dir, marker, None, false);
    // A committed self-update ends any retry (CLT-self-update-marker-marks-retry §6), and any echo
    // (CLT-self-update-echo-outlasts-restarts §3).
    clear_retry(state_dir);
    clear_echo(state_dir);
    crate::telemetry::count_self_update(crate::telemetry::UpdateResult::Committed);
    crate::audit::record(
        state_dir,
        crate::audit::Entry::new("self_update.committed", "committed")
            .text("version", &marker.version),
    );
    info!(version = %marker.version, "the new Client version committed itself");
}

/// Ends the update the marker describes: the marker goes, and the outcome the Server is owed —
/// failed when `error` says why — is recorded and handed back. Handed back rather than read back
/// from disk, because recording it can fail, and the outcome is still this run's to report.
fn finish(
    state_dir: &Path,
    marker: &UpdateMarker,
    error: Option<String>,
    rolled_back: bool,
) -> UpdateOutcome {
    // The echo of a failure is recorded before the outcome, so no crash leaves the failure
    // reported and the echo lost (CLT-self-update-echo-outlasts-restarts §1). A commit records
    // none (CLT-self-update-echo-outlasts-restarts §5).
    if error.is_some() {
        if let Ok(aggregate) = hex::decode(&marker.all_packages_hash_hex) {
            store_echo(state_dir, &aggregate);
        }
    }
    // The outcome before the marker goes: a crash in between leaves both, and the next start
    // reports the outcome once ([`UpdateOutcome::ends`]). The other order would leave neither.
    let outcome = UpdateOutcome {
        version: marker.version.clone(),
        package_hash_hex: marker.package_hash_hex.clone(),
        all_packages_hash_hex: marker.all_packages_hash_hex.clone(),
        error,
        rolled_back,
        retry: marker.retry,
    };
    store_outcome(state_dir, &outcome);
    let _ = std::fs::remove_file(marker_path(state_dir));
    outcome
}

const OUTCOME_FILE: &str = "update-outcome.json";

fn store_outcome(state_dir: &Path, outcome: &UpdateOutcome) {
    let json = serde_json::to_vec_pretty(outcome).expect("an UpdateOutcome serializes");
    if let Err(e) = crate::storage::write_private(&state_dir.join(OUTCOME_FILE), &json) {
        warn!(error = %e, "cannot record the self-update outcome; the Server will not hear it");
    }
}

fn load_outcome(state_dir: &Path) -> Option<UpdateOutcome> {
    let text = std::fs::read_to_string(state_dir.join(OUTCOME_FILE)).ok()?;
    serde_json::from_str(&text).ok()
}

/// Drops the recorded outcome once it has been reported to the Server.
pub fn clear_outcome(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(OUTCOME_FILE));
}

/// The file that records the one retry a rollback earns, in the state directory
/// (CLT-self-update-marker-marks-retry §3).
const RETRY_FILE: &str = "update-retry.json";

/// The one retry a rolled-back self-update earns (CLT-self-update-marker-marks-retry §3): the offer
/// it rolled back, when, and whether the echo of that offer has been withdrawn already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRetry {
    /// The aggregate of the offer that rolled back (`all_packages_hash`), hex-encoded.
    pub all_packages_hash_hex: String,
    /// When the previous version reported the rollback, in Unix seconds.
    pub rolled_back_at: u64,
    /// Whether the echo has been withdrawn: a spent retry earns no second one.
    pub spent: bool,
}

impl UpdateRetry {
    /// How long is left at `now` until `delay` from the rollback has passed; zero once it has. A
    /// clock stepped back gives no more than the whole delay.
    #[must_use]
    pub fn left(&self, delay: Duration, now: u64) -> Duration {
        let ends = self.rolled_back_at.saturating_add(delay.as_secs());
        Duration::from_secs(ends.saturating_sub(now)).min(delay)
    }
}

/// The retry that stands at a start, once the outcome this start reports, if any, is taken into
/// account (CLT-self-update-marker-marks-retry §1 to §3).
/// `delay` is `[packages] rollback_retry_secs`; `None` turns the retry off, and nothing is written
/// or read.
///
/// - A rollback (`rolled_back`) of an offer with no retry recorded writes one, unspent, at `now`.
/// - A rollback of the retry is final, and writes nothing: the outcome says it was the retry, or
///   the recorded retry names its offer (CLT-self-update-marker-marks-retry §5, §8).
/// - Any other outcome writes nothing: a failed check, signature or probe fails the same way again.
#[must_use]
pub fn retry_at_start(
    state_dir: &Path,
    reported: Option<&UpdateOutcome>,
    delay: Option<Duration>,
    now: u64,
) -> Option<UpdateRetry> {
    delay?;
    let recorded = load_retry(state_dir);
    let Some(rolled_back) = reported.filter(|outcome| {
        outcome.rolled_back && outcome.error.is_some() && !outcome.all_packages_hash_hex.is_empty()
    }) else {
        return recorded;
    };
    if rolled_back.retry
        || recorded
            .as_ref()
            .is_some_and(|retry| retry.all_packages_hash_hex == rolled_back.all_packages_hash_hex)
    {
        info!(
            version = %rolled_back.version,
            "the retried self-update rolled back again; the Server is not asked for it again"
        );
        return recorded;
    }
    let retry = UpdateRetry {
        all_packages_hash_hex: rolled_back.all_packages_hash_hex.clone(),
        rolled_back_at: now,
        spent: false,
    };
    if let Err(e) = store_retry(state_dir, &retry) {
        // Without the record a restart would not know of the retry: none is taken.
        warn!(error = %e, "cannot record the retry of the rolled-back self-update");
        return None;
    }
    info!(
        version = %rolled_back.version,
        "the rolled-back self-update is tried once more after the delay"
    );
    Some(retry)
}

/// Waits out what is `left` of the delay of a retry, then tells the run it is due
/// (CLT-self-update-marker-marks-retry §4).
pub async fn watch_retry(watch: RetryWatch, left: Duration) {
    tokio::time::sleep(left).await;
    watch.due();
}

fn retry_path(state_dir: &Path) -> PathBuf {
    state_dir.join(RETRY_FILE)
}

/// The recorded retry, if any. One that cannot be read is dropped: no retry is the behaviour
/// before CLT-self-update-marker-marks-retry, and the safe one.
#[must_use]
pub fn load_retry(state_dir: &Path) -> Option<UpdateRetry> {
    let text = std::fs::read_to_string(retry_path(state_dir)).ok()?;
    match serde_json::from_str(&text) {
        Ok(retry) => Some(retry),
        Err(e) => {
            warn!(error = %e, "the retry record is unreadable; ignoring it");
            clear_retry(state_dir);
            None
        }
    }
}

fn store_retry(state_dir: &Path, retry: &UpdateRetry) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(retry).expect("an UpdateRetry serializes");
    // Owner-only, as every file of the Client's in its state directory
    // (CLT-accounts-network-and-sysusers §21).
    crate::storage::write_private(&retry_path(state_dir), &json)
        .map_err(|e| format!("cannot write the retry record: {e}"))
}

/// Marks the recorded retry spent, and says whether it is now recorded so. False when there is
/// none, or it cannot be written: the echo then stays, since a restart would withdraw it again.
fn spend_retry(state_dir: &Path) -> bool {
    let Some(mut retry) = load_retry(state_dir) else {
        return false;
    };
    retry.spent = true;
    match store_retry(state_dir, &retry) {
        Ok(()) => {
            crate::audit::record(
                state_dir,
                crate::audit::Entry::new("self_update.retried", "retried")
                    .text("all_packages_hash", &retry.all_packages_hash_hex),
            );
            true
        }
        Err(e) => {
            warn!(error = %e, "cannot mark the retry spent; the echo stays");
            false
        }
    }
}

/// Removes the recorded retry: another offer arrived, or a self-update committed
/// (CLT-self-update-marker-marks-retry §6).
pub fn clear_retry(state_dir: &Path) {
    let _ = std::fs::remove_file(retry_path(state_dir));
}

/// The file that records the echo of a failed self-update, in the state directory
/// (CLT-self-update-echo-outlasts-restarts §1).
const ECHO_FILE: &str = "update-echo.json";

/// The echo of a failed self-update (CLT-self-update-echo-outlasts-restarts §1): the aggregate of
/// the offer, which every start echoes until another offer or a commit removes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct UpdateEcho {
    /// The aggregate of the offer that failed (`all_packages_hash`), hex-encoded.
    all_packages_hash_hex: String,
}

/// Records `aggregate` as the echo of a failed self-update. Nothing for an empty one, which
/// echoes nothing. A failure to write is logged: the echo still stands in this process.
fn store_echo(state_dir: &Path, aggregate: &[u8]) {
    if aggregate.is_empty() {
        return;
    }
    let echo = UpdateEcho {
        all_packages_hash_hex: hex::encode(aggregate),
    };
    let json = serde_json::to_vec_pretty(&echo).expect("an UpdateEcho serializes");
    // Owner-only, as every file of the Client's in its state directory
    // (CLT-accounts-network-and-sysusers §21).
    if let Err(e) = crate::storage::write_private(&state_dir.join(ECHO_FILE), &json) {
        warn!(error = %e, "cannot record the echo of the failed self-update; a restart loses it");
    }
}

/// The aggregate of the recorded echo of a failed self-update, if any
/// (CLT-self-update-echo-outlasts-restarts §2). One that cannot be read is dropped: the Server
/// then offers the set again, as before that decision.
#[must_use]
pub fn load_echo(state_dir: &Path) -> Option<Vec<u8>> {
    let text = std::fs::read_to_string(state_dir.join(ECHO_FILE)).ok()?;
    let aggregate = serde_json::from_str::<UpdateEcho>(&text)
        .ok()
        .and_then(|echo| hex::decode(echo.all_packages_hash_hex).ok())
        .filter(|aggregate| !aggregate.is_empty());
    if aggregate.is_none() {
        warn!("the echo record of a failed self-update is unreadable; ignoring it");
        clear_echo(state_dir);
    }
    aggregate
}

/// Removes the recorded echo: another offer arrived, a self-update committed, or the retry
/// withdraws it (CLT-self-update-echo-outlasts-restarts §3, §4).
fn clear_echo(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(ECHO_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(dir: &Path, attempts: u32) -> UpdateMarker {
        UpdateMarker {
            trace: None,
            previous_dir: dir.join("versions/opamp-client-1.0.0-aaaaaaa"),
            new_dir: dir.join("versions/opamp-client-2.0.0-bbbbbbb"),
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: "ef01".to_string(),
            attempts,
            switched_at: Some(1_000),
            supervisors: Vec::new(),
            replied: false,
            unhealthy: Vec::new(),
            rolling_back: None,
            retry: false,
        }
    }

    const DEADLINE: Duration = Duration::from_secs(1_800);

    /// A marker for the update from `previous_dir` to `new_dir` beneath `root`, each with a binary,
    /// `current` pointing at the new one, and the marker stored in `state`. Returns the marker,
    /// the layout, and the new version's binary.
    fn switched(root: &Path, state: &Path) -> (UpdateMarker, Layout, PathBuf) {
        std::fs::create_dir_all(state).expect("state");
        let marker = marker(root, 0);
        for version_dir in [&marker.previous_dir, &marker.new_dir] {
            std::fs::create_dir_all(version_dir).expect("version dir");
            std::fs::write(version_dir.join(BINARY_FILENAME), b"client").expect("binary");
        }
        let layout = Layout::new(root);
        layout
            .set_current(&marker.new_dir)
            .expect("point at the new version");
        store_marker(state, &marker).expect("store");
        let exe = marker.new_dir.join(BINARY_FILENAME);
        (marker, layout, exe)
    }

    /// The update marker and the outcome are the Client's alone, `0600`: the state directory they
    /// lie in is passed through by the process account's group where one is registered.
    /// Verifies: CLT-accounts-network-and-sysusers
    #[cfg(unix)]
    #[test]
    fn the_marker_and_the_outcome_are_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let written = marker(dir.path(), 1);
        store_marker(dir.path(), &written).expect("store");
        let mode = |path: &Path| {
            std::fs::metadata(path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(mode(&marker_path(dir.path())), 0o600);
        finish(dir.path(), &written, None, false);
        assert_eq!(mode(&dir.path().join(OUTCOME_FILE)), 0o600);
    }

    #[test]
    fn a_marker_round_trips_and_an_unreadable_one_is_dropped() {
        let dir = tempfile::tempdir().expect("tempdir");
        let written = marker(dir.path(), 1);
        store_marker(dir.path(), &written).expect("store");
        assert_eq!(load_marker(dir.path()), Some(written));

        // A marker we cannot parse would keep a Client on probation forever.
        std::fs::write(marker_path(dir.path()), "not json").expect("corrupt");
        assert_eq!(load_marker(dir.path()), None);
        assert!(
            !marker_path(dir.path()).exists(),
            "the unreadable marker is removed, not left to be re-read"
        );
    }

    /// The trace the install belongs to rides in the marker (CLT-agent-reports-and-measures §21) — and a marker
    /// written before that field existed still parses.
    ///
    /// The second half is the load-bearing one: an update in flight across a version bump is
    /// exactly when this file is read by a *different* build than the one that wrote it, and a
    /// marker that failed to parse there would put a Client on probation forever over a field that
    /// only decorates a trace.
    /// Verifies: CLT-agent-reports-and-measures
    #[test]
    fn a_marker_carries_its_trace_and_one_written_without_it_still_parses() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut written = marker(dir.path(), 1);
        written.trace = Some(TraceRef {
            trace_id: "4bf92f3577b34da6a3ce929d0e0e4736".to_string(),
            span_id: "00f067aa0ba902b7".to_string(),
        });
        store_marker(dir.path(), &written).expect("store");
        assert_eq!(load_marker(dir.path()), Some(written));

        // A marker an older Client wrote: every field but this one.
        let older = serde_json::json!({
            "previous_dir": dir.path().join("previous"),
            "new_dir": dir.path().join("new"),
            "version": "9.9.9",
            "package_hash_hex": "abcd",
            "attempts": 1,
        });
        std::fs::write(marker_path(dir.path()), older.to_string()).expect("write");
        let loaded = load_marker(dir.path()).expect("a marker without a trace still loads");
        assert_eq!(loaded.trace, None);
        assert_eq!(loaded.version, "9.9.9");
    }

    /// A crafted Server offer whose `version` carries `..` or a path separator must be refused
    /// before it is ever turned into a directory name — otherwise the staged binary lands outside
    /// `versions/` and `current` is pointed at it. The refusal happens ahead of the layout check,
    /// so it holds even where this test binary does not run from an install layout.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[test]
    fn install_refuses_a_version_that_would_escape_the_layout() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"payload").expect("write the artifact");

        for bad in [
            "1.0.0+../../../evil",
            "1.0.0-../x",
            "../../etc/cron.d/x",
            r"1.0.0+a\b",
            "latest",
        ] {
            let err = install(
                dir.path(),
                &artifact,
                bad,
                b"\x00",
                b"",
                &[],
                None,
                Ok(None),
            )
            .expect_err("a path-escaping version must be refused");
            assert!(
                err.contains("not a valid version"),
                "{bad:?} was not refused as a version: {err}"
            );
        }
    }

    /// A value that reads as a version but is not SemVer is refused as a Package version is: a
    /// numeric pre-release identifier with a leading zero, `1.0.0-01`, which the version parser
    /// accepts and SemVer 2.0.0 does not.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn install_refuses_a_version_that_is_not_semver() {
        assert!(fleet_core::version::parse("1.0.0-01").is_some());
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"payload").expect("write the artifact");
        let err = install(
            dir.path(),
            &artifact,
            "1.0.0-01",
            b"\x00",
            b"",
            &[],
            None,
            Ok(None),
        )
        .expect_err("a version that is not SemVer must be refused");
        assert!(err.contains("SemVer"), "{err}");
    }

    /// A Server offering an older release than the one running is refused before it can be staged,
    /// even though it may be validly signed — the refusal happens ahead of the layout check, so it
    /// holds regardless of where this test binary runs from. `0.0.1` is below any release this
    /// project builds.
    /// Verifies: CLT-self-update-commits-with-supervisors, PKG-versions-high-water-mark-floor, Q-6
    #[test]
    fn install_refuses_a_downgrade() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"payload").expect("write the artifact");

        let err = install(
            dir.path(),
            &artifact,
            "0.0.1",
            b"\x00",
            b"",
            &[],
            None,
            Ok(None),
        )
        .expect_err("an older release must be refused");
        assert!(
            err.contains("refusing to downgrade"),
            "an older version was not refused as a downgrade: {err}"
        );
    }

    /// An offered version below the floor kept for this Client's own Agent type is refused, though
    /// it orders above the running build; one at the floor passes that check; and floors that
    /// cannot be read refuse every version, naming why. Each refusal comes before the layout
    /// check, so it holds wherever this test binary runs from.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn the_self_update_refuses_a_version_below_its_types_floor() {
        let dir = tempfile::tempdir().expect("tempdir");
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"payload").expect("write the artifact");

        let below = install(
            dir.path(),
            &artifact,
            "99.0.0",
            b"\x00",
            b"",
            &[],
            None,
            Ok(Some("100.0.0".to_string())),
        )
        .expect_err("below the floor");
        assert!(
            below.contains("99.0.0") && below.contains("100.0.0") && below.contains("floor"),
            "{below}"
        );
        let at = install(
            dir.path(),
            &artifact,
            "100.0.0",
            b"\x00",
            b"",
            &[],
            None,
            Ok(Some("100.0.0".to_string())),
        )
        .expect_err("not in an install layout");
        assert!(
            !at.contains("the floor the operator signed"),
            "the floor passed it: {at}"
        );
        let unreadable = install(
            dir.path(),
            &artifact,
            "100.0.0",
            b"\x00",
            b"",
            &[],
            None,
            Err("the package floors file x/package-floors.json cannot be read".to_string()),
        )
        .expect_err("unreadable floors");
        assert!(unreadable.contains("package-floors.json"), "{unreadable}");
    }

    /// The marker written before the switch names the Supervisors that were healthy then, and a
    /// marker an older Client wrote names none.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[test]
    fn the_marker_names_the_supervisors_healthy_at_the_switch() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = root.path().join("state");
        let (previous, _, _) = switched(root.path(), &state);
        let healthy = ["otelcol".to_string(), "telegraf".to_string()];
        let marker = UpdateMarker::at_switch(
            &state,
            previous.previous_dir.clone(),
            previous.new_dir.clone(),
            "2.0.0",
            b"\xab",
            b"\xef",
            &healthy,
        );

        let held = Layout::new(root.path()).hold().expect("hold");
        switch(&state, &held, &marker).expect("switch");
        let written = load_marker(&state).expect("the marker is written");
        assert_eq!(written.supervisors, healthy);

        let older = serde_json::json!({
            "previous_dir": root.path().join("previous"),
            "new_dir": root.path().join("new"),
            "version": "9.9.9",
            "package_hash_hex": "abcd",
            "attempts": 1,
        });
        std::fs::write(marker_path(&state), older.to_string()).expect("write");
        let loaded = load_marker(&state).expect("a marker without Supervisors still loads");
        assert!(loaded.supervisors.is_empty(), "the reply alone commits it");
    }

    #[test]
    fn an_ordinary_start_finds_nothing_to_do() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            on_start(dir.path(), DEADLINE).expect("start"),
            Startup::Ordinary
        );
    }

    /// Verifies: CLT-self-update-commits-with-supervisors
    #[test]
    fn committing_replaces_the_marker_with_an_installed_outcome() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = marker(dir.path(), 1);
        store_marker(dir.path(), &marker).expect("store");

        commit(dir.path(), &marker);
        assert!(!marker_path(dir.path()).exists(), "no longer on probation");
        let outcome = load_outcome(dir.path()).expect("an outcome is owed");
        assert_eq!(outcome.version, "2.0.0");
        assert_eq!(outcome.error, None, "committing reports Installed");
        assert_eq!(
            outcome.all_packages_hash_hex, "ef01",
            "the offer's aggregate reaches the process that reports the outcome"
        );

        // The next start reports it, then it is gone.
        assert!(matches!(
            on_start(dir.path(), DEADLINE).expect("start"),
            Startup::Outcome(_)
        ));
        clear_outcome(dir.path());
        assert_eq!(
            on_start(dir.path(), DEADLINE).expect("start"),
            Startup::Ordinary
        );
    }

    /// SRV-deployments-and-pinned-rollouts: the directory a process runs from says which version was *pointed at*; only the
    /// binary says which one came up. A commit that trusted the pointer would report a version this
    /// host does not run, and the fleet would then hold the package back over a claim the program
    /// denies — the state SRV-deployments-and-pinned-rollouts is about, created by the very mechanism meant to end it.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[test]
    fn taking_over_needs_the_binary_to_be_the_version_the_marker_names() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = marker(dir.path(), 1);
        std::fs::create_dir_all(&marker.new_dir).expect("the new version directory");

        assert!(
            took_over("2.0.0", Some(&marker.new_dir), &marker),
            "the version the marker names, running from the directory it named"
        );
        assert!(
            took_over("2.0.0+a1b2c3d", Some(&marker.new_dir), &marker),
            "the build metadata takes no part in it (OPS-cargo-decides-product-version)"
        );
        assert!(
            !took_over("1.0.0", Some(&marker.new_dir), &marker),
            "the pointer leads to 2.0.0, but 1.0.0 is what came up: the update did not take effect"
        );
        assert!(
            !took_over("2.0.0", Some(&marker.previous_dir), &marker),
            "and the right version from the wrong directory is no take-over either"
        );
        assert!(
            !took_over("2.0.0", None, &marker),
            "a Client outside the layout has no version directory to have taken over"
        );
    }

    /// The old version finding the marker means the switch never took hold — reported as a
    /// failure rather than silently forgotten, since the Server was told `Installing`.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[test]
    fn the_old_version_finding_a_marker_reports_the_update_as_failed() {
        let dir = tempfile::tempdir().expect("tempdir");
        // `new_dir` is a path this test binary certainly does not run from.
        store_marker(dir.path(), &marker(dir.path(), 0)).expect("store");

        let startup = on_start(dir.path(), DEADLINE).expect("start");
        let Startup::Outcome(outcome) = startup else {
            panic!("expected an owed outcome, got {startup:?}");
        };
        assert_eq!(outcome.version, "2.0.0");
        assert!(
            outcome
                .error
                .as_deref()
                .is_some_and(|e| e.contains("did not take over")),
            "got {:?}",
            outcome.error
        );
        assert!(!marker_path(dir.path()).exists());
    }

    /// A new version that does not stay up is rolled back: after its last attempt `current` points
    /// at the previous version again, and the Server is owed `InstallFailed` with the reason. The
    /// attempts before it run on probation.
    /// Verifies: CLT-self-update-commits-with-supervisors, G-10, G-11
    #[test]
    fn a_new_version_that_does_not_stay_up_is_rolled_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("install");
        let state = dir.path().join("state");
        std::fs::create_dir_all(&state).expect("state");
        let marker = marker(&root, 0);
        for version_dir in [&marker.previous_dir, &marker.new_dir] {
            std::fs::create_dir_all(version_dir).expect("version dir");
            std::fs::write(version_dir.join(BINARY_FILENAME), b"client").expect("binary");
        }
        let layout = Layout::new(&root);
        layout
            .set_current(&marker.new_dir)
            .expect("point at the new version");
        store_marker(&state, &marker).expect("store");
        let exe = marker.new_dir.join(BINARY_FILENAME);

        for attempt in 1..=MAX_ATTEMPTS {
            let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_000).expect("start");
            assert!(
                matches!(&startup, Startup::OnProbation(m) if m.attempts == attempt),
                "attempt {attempt}: {startup:?}"
            );
        }
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_000).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
            "current points back at the previous version"
        );
        assert!(!marker_path(&state).exists());
        let owed = load_outcome(&state).expect("an outcome is owed");
        assert_eq!(owed.version, "2.0.0");
        assert!(
            owed.error
                .as_deref()
                .is_some_and(|e| e.contains("did not stay up")),
            "{owed:?}"
        );

        // The previous version comes up next and reports the failure.
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = on_start_as(&state, &previous, "1.0.0", DEADLINE, 1_000).expect("start");
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.error.is_some()),
            "{startup:?}"
        );
    }

    /// A rollback is on the Client's audit record, with the version it rolled back and why.
    /// Verifies: SEC-client-audit-record-chained
    #[test]
    fn a_rollback_is_on_the_audit_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _, exe) = switched(&dir.path().join("install"), &state);
        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();

        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, past).expect("start");

        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let entries = crate::audit::entries(&state);
        let rollback = entries
            .iter()
            .find(|entry| entry["event"] == "self_update.rolled_back")
            .unwrap_or_else(|| panic!("no rollback on the record: {entries:#?}"));
        assert_eq!(rollback["version"], "2.0.0");
        assert_eq!(rollback["agent"], crate::audit::CLIENT);
        assert!(
            rollback["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("1800 s")),
            "{rollback}"
        );
    }

    /// A start that finds the deadline from the switch passed points `current` back and exits, as a
    /// start past its attempts does, though the version has used one attempt only.
    /// Verifies: CLT-self-update-deadline-names-cause
    #[test]
    fn a_start_past_the_deadline_points_current_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = switched(&dir.path().join("install"), &state);
        let switched_at = marker.switched_at.expect("the switch time");

        // A restart within the deadline proceeds on probation, and the deadline still counts from
        // the switch the marker records.
        let within = switched_at + DEADLINE.as_secs() - 1;
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, within).expect("start");
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.switched_at == Some(switched_at)),
            "{startup:?}"
        );

        let past = switched_at + DEADLINE.as_secs();
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, past).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
            "current points back at the previous version"
        );
        assert!(!marker_path(&state).exists());
        let owed = load_outcome(&state).expect("an outcome is owed");
        assert!(owed.rolled_back, "{owed:?}");
    }

    /// A marker an older Client wrote names no switch. The first start writes its own time into
    /// it, and the deadline counts from there on every later start.
    /// Verifies: CLT-self-update-deadline-names-cause
    #[test]
    fn a_marker_without_a_switch_time_gets_one_on_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        marker.switched_at = None;
        store_marker(&state, &marker).expect("store an old marker");

        let first = 50_000;
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, first).expect("start");
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.switched_at == Some(first)),
            "{startup:?}"
        );
        assert_eq!(
            load_marker(&state).expect("the marker stays").switched_at,
            Some(first),
            "the time is written into the marker"
        );

        let later = first + 60;
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, later).expect("start");
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.switched_at == Some(first)),
            "a later start keeps the first one's time: {startup:?}"
        );
    }

    /// A run rolled back at its deadline without a reply leaves the previous version an outcome
    /// that names the Server and the deadline, failed and counted as a rollback. The Supervisors
    /// down do not change that.
    /// Verifies: CLT-self-update-deadline-names-cause
    #[test]
    fn the_outcome_of_a_deadline_rollback_names_the_deadline() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, layout, exe) = switched(&dir.path().join("install"), &state);
        record_probation(&state, &mut marker, false, &["otelcol-0".to_string()]).expect("record");

        roll_back(&state, &exe, &marker, past_deadline(&marker, DEADLINE)).expect("roll back");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
        );

        // The previous version comes up next and reports it.
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = on_start_as(&state, &previous, "1.0.0", DEADLINE, 0).expect("start");
        let Startup::Outcome(outcome) = startup else {
            panic!("expected an owed outcome, got {startup:?}");
        };
        assert!(
            outcome
                .error
                .as_deref()
                .is_some_and(|e| e.contains("did not reach the Server within 1800 s")),
            "{outcome:?}"
        );
        assert_eq!(
            outcome.failure(),
            Some(crate::telemetry::UpdateResult::RolledBack)
        );
    }

    /// `current` made immovable: a directory with content where the pointer stands.
    #[cfg(unix)]
    fn block_current(layout: &Layout) {
        std::fs::remove_file(layout.current()).expect("the pointer");
        std::fs::create_dir(layout.current()).expect("a directory");
        std::fs::write(layout.current().join("blocker"), b"").expect("content");
    }

    /// The pointer stands again, at `version_dir`.
    #[cfg(unix)]
    fn unblock_current(layout: &Layout, version_dir: &Path) {
        std::fs::remove_dir_all(layout.current()).expect("the directory");
        layout.set_current(version_dir).expect("the pointer");
    }

    /// A rollback records its cause in the marker before `current` moves. A run that stops in
    /// between leaves the previous version the rollback to report, with its cause and the retry it
    /// earns (CLT-self-update-deadline-names-cause §5, CLT-self-update-marker-marks-retry §2).
    /// Verifies: CLT-self-update-deadline-names-cause, CLT-self-update-marker-marks-retry
    #[cfg(unix)]
    #[test]
    fn a_rollback_cut_short_after_the_pointer_moved_still_reports_its_cause() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = switched(&dir.path().join("install"), &state);
        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();
        block_current(&layout);
        assert!(on_start_as(&state, &exe, "2.0.0", DEADLINE, past).is_err());
        assert_eq!(load_outcome(&state), None, "nothing finished");
        let recorded = load_marker(&state).expect("the marker stays");
        assert!(
            recorded
                .rolling_back
                .as_deref()
                .is_some_and(|reason| reason.contains("within 1800 s")),
            "{recorded:?}"
        );

        // The pointer moved, and the run stopped before it finished.
        unblock_current(&layout, &marker.previous_dir);
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = on_start_as(&state, &previous, "1.0.0", DEADLINE, past).expect("start");
        let Startup::Outcome(outcome) = startup else {
            panic!("expected an owed outcome, got {startup:?}");
        };
        assert!(outcome.rolled_back, "{outcome:?}");
        assert!(
            outcome
                .error
                .as_deref()
                .is_some_and(|e| e.contains("did not reach the Server within 1800 s")),
            "{outcome:?}"
        );
        assert!(!marker_path(&state).exists());
        assert!(
            retry_at_start(&state, Some(&outcome), Some(Duration::from_secs(60)), past).is_some(),
            "the rollback earns its retry"
        );
    }

    /// A rollback cut short before `current` moved is done again by the next start of the new
    /// version, with the recorded cause, though that start is within the deadline and its
    /// attempts (CLT-self-update-deadline-names-cause §5).
    /// Verifies: CLT-self-update-deadline-names-cause
    #[cfg(unix)]
    #[test]
    fn a_rollback_cut_short_before_the_pointer_moved_is_done_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = switched(&dir.path().join("install"), &state);
        let switched_at = marker.switched_at.expect("the switch time");
        block_current(&layout);
        let past = switched_at + DEADLINE.as_secs();
        assert!(on_start_as(&state, &exe, "2.0.0", DEADLINE, past).is_err());

        unblock_current(&layout, &marker.new_dir);
        let within = switched_at + 1;
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, within).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
        );
        let owed = load_outcome(&state).expect("an outcome is owed");
        assert!(owed.rolled_back, "{owed:?}");
        assert!(
            owed.error
                .as_deref()
                .is_some_and(|e| e.contains("within 1800 s")),
            "the recorded cause: {owed:?}"
        );
    }

    /// `finish` stores the outcome before the marker goes. A start that finds both reports the
    /// outcome once and drops the marker: the new version that committed runs no second
    /// probation, and the previous version reports the rollback, not a switch that did not take
    /// over (CLT-self-update-commits-with-supervisors §9, CLT-self-update-deadline-names-cause §5).
    /// Verifies: CLT-self-update-commits-with-supervisors, CLT-self-update-deadline-names-cause
    #[test]
    fn a_marker_left_beside_its_outcome_is_reported_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let ended = |error: Option<&str>, rolled_back: bool| UpdateOutcome {
            version: marker.version.clone(),
            package_hash_hex: marker.package_hash_hex.clone(),
            all_packages_hash_hex: marker.all_packages_hash_hex.clone(),
            error: error.map(ToString::to_string),
            rolled_back,
            retry: false,
        };

        // The commit stored `Installed`, and the run stopped before the marker went.
        store_outcome(&state, &ended(None, false));
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_001).expect("start");
        assert_eq!(startup, Startup::Outcome(ended(None, false).into()));
        assert!(!marker_path(&state).exists());
        clear_outcome(&state);
        assert_eq!(
            on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_002).expect("start"),
            Startup::Ordinary,
            "reported once"
        );

        // The rollback stored its outcome, and the run stopped before the marker went.
        store_marker(&state, &marker).expect("store");
        let rolled_back = ended(Some("did not reach the Server within 1800 s"), true);
        store_outcome(&state, &rolled_back);
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = on_start_as(&state, &previous, "1.0.0", DEADLINE, 1_001).expect("start");
        assert_eq!(startup, Startup::Outcome(rolled_back.into()));
        assert!(!marker_path(&state).exists());
    }

    /// A run on probation that had a reply records it in the marker, with the named Supervisors
    /// still down. A rollback at the deadline then names those Supervisors, in the run and on a
    /// start past the deadline, and so does the audit record.
    /// Verifies: CLT-self-update-deadline-names-cause
    #[test]
    fn a_deadline_rollback_after_a_reply_names_the_supervisors() {
        let names = ["otelcol-0".to_string(), "otelcol-2".to_string()];
        let reason = "reached the Server, but its Supervisors otelcol-0, otelcol-2 were not \
                      healthy again within 1800 s";

        // In the run: the deadline passes with the reply and the Supervisors recorded.
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        record_probation(&state, &mut marker, true, &names).expect("record");
        roll_back(&state, &exe, &marker, past_deadline(&marker, DEADLINE)).expect("roll back");
        let owed = load_outcome(&state).expect("an outcome is owed");
        assert!(
            owed.error.as_deref().is_some_and(|e| e.contains(reason)),
            "{owed:?}"
        );
        assert!(owed.rolled_back, "{owed:?}");
        let entries = crate::audit::entries(&state);
        assert!(
            entries
                .iter()
                .any(|entry| entry["event"] == "self_update.rolled_back"
                    && entry["reason"].as_str().is_some_and(|r| r.contains(reason))),
            "{entries:#?}"
        );

        // On a start past the deadline: the marker on disk carries both facts.
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();
        let mut installer = Installer::new(state.clone(), None, Some(marker), DEADLINE);
        installer.record_probation(true, &names);
        let stored = load_marker(&state).expect("the marker stays");
        assert!(stored.replied);
        assert_eq!(stored.unhealthy, names);
        installer.record_probation(false, &names[1..]);
        assert!(
            load_marker(&state).expect("the marker stays").replied,
            "a recorded reply stays"
        );
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, past).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let owed = load_outcome(&state).expect("an outcome is owed");
        assert!(
            owed.error
                .as_deref()
                .is_some_and(|e| e
                    .contains("its Supervisors otelcol-2 were not healthy again within 1800 s")),
            "{owed:?}"
        );
    }

    /// The run's timer resolves when what is left of the deadline has run out, not before, and
    /// never after a reply has committed the version. Under a paused clock.
    /// Verifies: CLT-self-update-deadline-names-cause
    #[tokio::test(start_paused = true)]
    async fn the_watch_passes_when_the_deadline_runs_out() {
        let mut update = super::super::SelfUpdate::default();
        let left = Duration::from_secs(600);
        let mut timer = tokio::spawn(watch_deadline(update.watch_probation(), left));

        tokio::time::sleep(left - Duration::from_secs(1)).await;
        assert!(
            tokio::time::timeout(Duration::ZERO, &mut timer)
                .await
                .is_err(),
            "the deadline has not passed yet"
        );
        tokio::time::timeout(Duration::from_secs(2), &mut timer)
            .await
            .expect("the timer resolves at the deadline")
            .expect("the timer task");

        // A reply first ends the watch, and the timer never resolves.
        let mut answered = super::super::SelfUpdate::default();
        let timer = tokio::spawn(watch_deadline(answered.watch_probation(), left));
        answered.server_answered(&[]);
        assert!(
            tokio::time::timeout(left * 2, timer).await.is_err(),
            "the watch has ended"
        );
    }

    /// Only a rollback earns a retry. The previous version reporting a rollback past its attempts
    /// records one, unspent, naming the offer's aggregate and the time. An update that did not
    /// take over, and an install the check refuses, record none.
    /// Verifies: CLT-self-update-marker-marks-retry
    #[test]
    fn a_rollback_writes_a_retry_and_a_failed_probe_does_not() {
        const DELAY: Option<Duration> = Some(Duration::from_secs(21_600));
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        for _ in 0..MAX_ATTEMPTS {
            on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_000).expect("start");
        }
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_000).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let Startup::Outcome(rollback) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, 1_000).expect("start")
        else {
            panic!("the previous version owes the outcome");
        };

        let retry = retry_at_start(&state, Some(&rollback), DELAY, 5_000);
        let expected = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 5_000,
            spent: false,
        };
        assert_eq!(retry.as_ref(), Some(&expected));
        assert_eq!(load_retry(&state), Some(expected), "a start reads it back");
        assert_eq!(
            retry_at_start(&state, None, DELAY, 9_000),
            load_retry(&state),
            "a later start holds the recorded retry"
        );

        // An update that did not take over is reported failed, not rolled back.
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("state");
        store_marker(&other, &marker).expect("store");
        let Startup::Outcome(not_taken) =
            on_start_as(&other, &previous, "1.0.0", DEADLINE, 1_000).expect("start")
        else {
            panic!("an outcome is owed");
        };
        assert!(!not_taken.rolled_back);
        assert_eq!(retry_at_start(&other, Some(&not_taken), DELAY, 5_000), None);
        assert!(!retry_path(&other).exists());

        // An install the check refuses fails in its own process, and records nothing.
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"client").expect("artifact");
        let refused = install(
            &other,
            &artifact,
            "0.0.1",
            b"h",
            b"agg",
            &[],
            None,
            Ok(None),
        );
        assert!(refused.is_err());
        assert!(!retry_path(&other).exists());
    }

    /// A failed self-update records its echo where it records the outcome, so the echo stands
    /// before any process reports the failure: after a rollback, and after an update that did not
    /// take over. A commit records none, and removes one that stands.
    /// Verifies: CLT-self-update-echo-outlasts-restarts
    #[test]
    fn a_failed_self_update_writes_its_echo_before_it_reports() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        for _ in 0..MAX_ATTEMPTS {
            on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_000).expect("start");
            assert_eq!(
                load_echo(&state),
                None,
                "a version on probation echoes nothing"
            );
        }
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_000).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert!(
            load_outcome(&state).is_some(),
            "the rollback is not reported yet"
        );
        assert_eq!(load_echo(&state), Some(vec![0xef, 0x01]), "the rollback");

        // An update that did not take over, reported by the previous version.
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("state");
        store_marker(&other, &marker).expect("store");
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = on_start_as(&other, &previous, "1.0.0", DEADLINE, 1_000).expect("start");
        assert!(matches!(startup, Startup::Outcome(_)), "{startup:?}");
        assert_eq!(load_echo(&other), Some(vec![0xef, 0x01]), "not taken over");

        // A commit writes none, and removes the one that stands.
        commit(&other, &marker);
        assert_eq!(load_outcome(&other).and_then(|o| o.error), None);
        assert_eq!(load_echo(&other), None, "a commit");
    }

    /// The retried offer rolling back again is final: the spent retry stays as it was, and no new
    /// one is written for that aggregate. A rollback of another offer earns its own.
    /// Verifies: CLT-self-update-marker-marks-retry
    #[test]
    fn a_second_rollback_of_the_same_offer_writes_no_retry() {
        const DELAY: Option<Duration> = Some(Duration::from_secs(21_600));
        let dir = tempfile::tempdir().expect("tempdir");
        let spent = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 1_000,
            spent: true,
        };
        store_retry(dir.path(), &spent).expect("store");
        let mut rollback = UpdateOutcome {
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: "ef01".to_string(),
            error: Some("the new version 2.0.0 did not reach the Server within 1800 s".to_string()),
            rolled_back: true,
            retry: false,
        };

        let retry = retry_at_start(dir.path(), Some(&rollback), DELAY, 30_000);
        assert_eq!(retry.as_ref(), Some(&spent), "no new retry");
        assert_eq!(load_retry(dir.path()), Some(spent));

        rollback.all_packages_hash_hex = "ef02".to_string();
        let retry = retry_at_start(dir.path(), Some(&rollback), DELAY, 30_000);
        assert_eq!(
            retry,
            Some(UpdateRetry {
                all_packages_hash_hex: "ef02".to_string(),
                rolled_back_at: 30_000,
                spent: false,
            })
        );
    }

    /// The install of the offer a spent retry names marks its marker as the retry. An unspent
    /// retry, a spent one of another offer, and no retry mark nothing, and an unmarked marker
    /// writes no mark.
    /// Verifies: CLT-self-update-marker-marks-retry
    #[test]
    fn an_install_of_a_spent_retrys_offer_marks_the_marker_as_the_retry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at_switch = || {
            UpdateMarker::at_switch(
                dir.path(),
                dir.path().join("previous"),
                dir.path().join("new"),
                "2.0.0",
                b"\xab",
                b"\xef\x01",
                &[],
            )
        };
        assert!(!at_switch().retry, "no retry recorded");
        let mut retry = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 1_000,
            spent: false,
        };
        store_retry(dir.path(), &retry).expect("store");
        assert!(!at_switch().retry, "the retry is not spent");
        retry.all_packages_hash_hex = "ef02".to_string();
        retry.spent = true;
        store_retry(dir.path(), &retry).expect("store");
        assert!(!at_switch().retry, "the spent retry names another offer");

        let unmarked = serde_json::to_value(at_switch()).expect("serialize");
        assert!(unmarked.get("retry").is_none(), "{unmarked}");

        retry.all_packages_hash_hex = "ef01".to_string();
        store_retry(dir.path(), &retry).expect("store");
        let marked = at_switch();
        assert!(marked.retry);
        store_marker(dir.path(), &marked).expect("store");
        assert_eq!(load_marker(dir.path()), Some(marked), "the mark is stored");
    }

    /// The retry rolls back after an offer of another aggregate removed `update-retry.json`
    /// during its probation. The rollback is final: the previous version records no retry, and
    /// the echo of the offer stands.
    /// Verifies: CLT-self-update-marker-marks-retry
    #[cfg(unix)]
    #[test]
    fn a_rollback_of_the_retry_is_final_though_its_retry_file_is_gone() {
        const DELAY: Option<Duration> = Some(Duration::from_secs(21_600));
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let spent = UpdateRetry {
            all_packages_hash_hex: marker.all_packages_hash_hex.clone(),
            rolled_back_at: 1_000,
            spent: true,
        };
        store_retry(&state, &spent).expect("store");
        let marker = UpdateMarker::at_switch(
            &state,
            marker.previous_dir,
            marker.new_dir,
            "2.0.0",
            b"\xab\xcd",
            b"\xef\x01",
            &[],
        );
        assert!(marker.retry);
        store_marker(&state, &marker).expect("store");
        // The offer of another aggregate, held for the probation, ends the retry.
        clear_retry(&state);

        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();
        let startup = on_start_as(&state, &exe, "2.0.0", DEADLINE, past).expect("start");
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let Startup::Outcome(rollback) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, past).expect("start")
        else {
            panic!("the previous version owes the outcome");
        };
        assert!(rollback.rolled_back && rollback.retry, "{rollback:?}");

        assert_eq!(retry_at_start(&state, Some(&rollback), DELAY, past), None);
        assert!(!retry_path(&state).exists(), "no retry is recorded");
        assert_eq!(load_echo(&state), Some(vec![0xef, 0x01]), "the echo stands");
    }

    /// A marker an older version wrote has no mark, and reads as not a retry: its rollback earns
    /// the one retry when no `update-retry.json` names its offer.
    /// Verifies: CLT-self-update-marker-marks-retry
    #[cfg(unix)]
    #[test]
    fn a_marker_without_the_mark_reads_as_not_a_retry() {
        const DELAY: Option<Duration> = Some(Duration::from_secs(21_600));
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, _) = switched(&dir.path().join("install"), &state);
        // The rollback an older version decided, and the pointer it moved back.
        let older = serde_json::json!({
            "previous_dir": marker.previous_dir,
            "new_dir": marker.new_dir,
            "version": "2.0.0",
            "package_hash_hex": "abcd",
            "all_packages_hash_hex": "ef01",
            "attempts": 4,
            "switched_at": 1_000,
            "rolling_back": "the new version 2.0.0 did not stay up after 3 attempts",
        });
        std::fs::write(marker_path(&state), older.to_string()).expect("write");
        layout
            .set_current(&marker.previous_dir)
            .expect("point back");
        assert!(!load_marker(&state).expect("the older marker loads").retry);

        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let Startup::Outcome(rollback) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, 2_000).expect("start")
        else {
            panic!("the previous version owes the outcome");
        };
        assert!(rollback.rolled_back && !rollback.retry, "{rollback:?}");
        assert_eq!(
            retry_at_start(&state, Some(&rollback), DELAY, 2_000),
            Some(UpdateRetry {
                all_packages_hash_hex: "ef01".to_string(),
                rolled_back_at: 2_000,
                spent: false,
            }),
            "the rollback earns the one retry"
        );
    }

    /// A binary that cannot run at all is the failure class no post-restart mechanism can catch,
    /// because it never gets far enough to count an attempt. Refusing it is the whole reason the
    /// probe happens before the pointer moves.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[test]
    fn the_probe_refuses_a_binary_that_cannot_run() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("not-there");
        assert!(probe(&missing, "2.0.0").is_err());
    }

    /// A program that runs happily and answers something else: offered under the configured
    /// package name, and still not this Client. Unix-only because the impostor is a shell script;
    /// what it proves is platform-independent.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[cfg(unix)]
    #[test]
    fn the_probe_refuses_a_binary_that_is_not_this_client() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let binary = dir.path().join("impostor");
        std::fs::write(&binary, "#!/bin/sh\necho hello\n").expect("write");
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("chmod");

        let err = probe(&binary, "2.0.0").expect_err("an impostor must be refused");
        assert!(err.contains("not an OpAMP Fleet Client"), "got {err}");
    }

    /// Verifies: CLT-self-update-commits-with-supervisors
    #[cfg(unix)]
    #[test]
    fn the_probe_refuses_a_client_of_the_wrong_version() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let binary = dir.path().join("client");
        std::fs::write(
            &binary,
            format!("#!/bin/sh\necho '{SELF_CHECK_TOKEN}1.0.0'\n"),
        )
        .expect("write");
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("chmod");

        let err = probe(&binary, "2.0.0").expect_err("a version mismatch must be refused");
        assert!(err.contains("reports version"), "got {err}");
        // The same binary at the version it claims is accepted.
        probe(&binary, "1.0.0").expect("the versions agree");
    }

    /// OPS-cargo-decides-product-version, and the failure that prompted it: a package is uploaded under the release number,
    /// while the binary in it reports the commit it was built from. Those are the same release.
    /// Verifies: OPS-cargo-decides-product-version, CLT-self-update-commits-with-supervisors
    #[cfg(unix)]
    #[test]
    fn the_probe_ignores_the_commit_a_build_came_from() {
        let dir = tempfile::tempdir().expect("tempdir");
        let binary = self_check_stub(dir.path(), "0.1.1+799e36a");

        probe(&binary, "0.1.1").expect("the release number is what an operator uploads");
        probe(&binary, "0.1.1+799e36a").expect("and the full string still works");
        // A rebuild of the same release passes too; which bytes arrived is the content hash's
        // question (PKG-signed-packages-and-delivery), never this one.
        probe(&binary, "0.1.1+deadbee").expect("same release, other build");
    }

    /// What is deliberately *not* dropped: a development build is not the release it heads for
    /// (OPS-cargo-decides-product-version), and this is the last gate that can refuse one before a fleet installs it.
    /// Verifies: CLT-self-update-commits-with-supervisors
    #[cfg(unix)]
    #[test]
    fn the_probe_refuses_a_development_build_offered_as_a_release() {
        let dir = tempfile::tempdir().expect("tempdir");
        let binary = self_check_stub(dir.path(), "0.1.1-dev+799e36a");

        let err = probe(&binary, "0.1.1").expect_err("a -dev build is not the release");
        assert!(err.contains("reports version"), "got {err}");
        probe(&binary, "0.1.1-dev").expect("offered as what it is, it installs");
    }

    /// A Server may offer a value that is not a version at all — including the `0.1.1 799e36a` a
    /// query string makes of an unencoded `+` — and the probe refuses it (PKG-versions-high-water-mark-floor §21).
    /// Verifies: CLT-self-update-commits-with-supervisors, PKG-versions-high-water-mark-floor
    #[cfg(unix)]
    #[test]
    fn the_probe_refuses_an_offer_that_is_not_a_version() {
        let dir = tempfile::tempdir().expect("tempdir");
        let binary = self_check_stub(dir.path(), "0.1.1+799e36a");

        for offered in ["0.1.1 799e36a", "latest", "v0.1.1", ""] {
            assert!(
                probe(&binary, offered).is_err(),
                "{offered:?} must not install"
            );
        }
    }

    /// A stand-in for a staged Client: it answers the self-check with the version it is told to.
    #[cfg(unix)]
    fn self_check_stub(dir: &Path, reports: &str) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;

        let binary = dir.join("staged-client");
        std::fs::write(
            &binary,
            format!("#!/bin/sh\necho '{SELF_CHECK_TOKEN}{reports}'\n"),
        )
        .expect("write");
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        binary
    }
}
