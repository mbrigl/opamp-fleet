//! The Client replacing its own binary on the CLT-accounts-network-and-sysusers version directories (CLT-self-update-commits-via-record): the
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
//! (CLT-self-update-deadline-server-fallback).
//!
//! **Once more.** A rollback that the previous version reports leaves an [`UpdateRetry`] in the
//! self-update record. After `[packages] rollback_retry_secs` the run withdraws the echo of that
//! offer once, through [`watch_retry`], so the Server offers it one more time
//! (CLT-self-update-retry-in-record).
//!
//! **One record.** The marker, the outcome, the retry and the echo are the four parts of one
//! [`SelfUpdateRecord`], `self-update.json` in the state directory. Every step replaces the record
//! whole by one atomic write, so a crash leaves it as it was before a step or after it
//! (CLT-self-update-state-one-record).
//!
//! The probe and the counter cover different failures and neither covers both. A binary that
//! cannot exec at all never reaches [`on_start`] to count anything, which is why it is proved
//! before the pointer moves; a binary that starts and then will not stay up cannot be caught by a
//! probe that only watched it print a line, which is why the counter exists.

use std::path::{Path, PathBuf};
use std::time::Duration;

use fleet_util::nofollow::HeldDir;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use super::{RetryWatch, SelfInstall, SelfUpdater, SELF_CHECK_TOKEN};
use crate::install;
use crate::service::layout::{self, HeldLayout, Layout, BINARY_FILENAME};
use crate::supervisor::ports::PackageFloors;

/// The self-update record in the Client's state directory, which survives the version switch
/// because it is outside `versions/` (CLT-self-update-state-one-record §1).
const RECORD_FILE: &str = "self-update.json";

/// The marker 0.8.8 leaves for the version it switched to. A start reads it once, as the
/// probation of the record (CLT-self-update-state-one-record §6).
const MARKER_OF_0_8_8: &str = "update-marker.json";

/// The outcome 0.8.8 reads at its start. Only a rollback to 0.8.8 writes it
/// (CLT-self-update-state-one-record §7).
const OUTCOME_OF_0_8_8: &str = "update-outcome.json";

/// The most a record or a marker of 0.8.8 is read up to: far above the few hundred bytes either
/// holds.
const RECORD_LIMIT: u64 = 1024 * 1024;

/// How many starts a new version gets to [`commit`] itself before it is rolled back.
///
/// Each attempt costs the service manager's restart delay, so this is a handful of seconds of
/// crash-looping and not more. One would be too few — a host under load can lose a start to
/// something unrelated to the new binary — and many would leave a fleet crash-looping on a broken
/// version for minutes while it counted.
const MAX_ATTEMPTS: u32 = 3;

/// What the process that switched the pointer tells the one that comes after it: the probation of
/// the self-update record (CLT-self-update-state-one-record §3).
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
    /// process that reports the terminal status echoes it (CLT-self-update-commits-via-record §10), and
    /// it never saw the offer. Without it a version rolled back is offered the failed one again,
    /// installs it again, and the host loops. Absent in a marker an older Client wrote.
    #[serde(default)]
    pub all_packages_hash_hex: String,
    /// How many times a process has started and found this marker.
    pub attempts: u32,
    /// When the installing run moved `current`, in Unix seconds: the probation deadline counts
    /// from here across every restart (CLT-self-update-deadline-server-fallback §2). Absent in a
    /// marker an older Client wrote; the first start that finds it so writes its own time.
    #[serde(default)]
    pub switched_at: Option<u64>,
    /// The `[[supervisor]]` blocks whose Agent reported healthy at the switch: each must report
    /// healthy again before the new version commits, unless it has left the set
    /// (CLT-self-update-commits-via-record §7, §9). Absent in a marker an older Client
    /// wrote, which names none: the Server's reply alone commits it.
    #[serde(default)]
    pub supervisors: Vec<String>,
    /// Whether the Server has replied to a run of this version on probation
    /// (CLT-self-update-deadline-server-fallback §5). Absent in a marker an older Client wrote.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replied: bool,
    /// The named Supervisors that were not healthy again when the run last looked: once the
    /// deadline has passed, those it rolled back for (CLT-self-update-deadline-server-fallback §5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unhealthy: Vec<String>,
    /// Why this version is rolled back, written before `current` moves back: a start after a crash
    /// in between still reports the rollback and its cause, and the retry it earns
    /// (CLT-self-update-deadline-server-fallback §5, CLT-self-update-retry-in-record §2). Absent
    /// until a rollback is decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rolling_back: Option<String>,
    /// Whether this run is the retry of an offer that rolled back once: a rollback of it is final
    /// whether or not the record still holds the retry (CLT-self-update-retry-in-record §5,
    /// §7). Absent in a marker an older Client wrote, which is no retry
    /// (CLT-self-update-retry-in-record §8).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retry: bool,
    /// Whether this probation came from the marker of 0.8.8: its rollback leaves the outcome that
    /// version reads (CLT-self-update-state-one-record §6, §7).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub from_0_8_8: bool,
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
    /// (CLT-self-update-commits-via-record §7), and the trace of the install, if any. The
    /// switch marks it as the retry, from the record it reads.
    #[must_use]
    pub fn at_switch(
        previous_dir: PathBuf,
        new_dir: PathBuf,
        version: &str,
        package_hash: &[u8],
        all_packages_hash: &[u8],
        healthy: &[String],
    ) -> Self {
        UpdateMarker {
            previous_dir,
            new_dir,
            version: version.to_string(),
            package_hash_hex: hex::encode(package_hash),
            all_packages_hash_hex: hex::encode(all_packages_hash),
            attempts: 0,
            switched_at: Some(unix_now()),
            supervisors: healthy.to_vec(),
            replied: false,
            unhealthy: Vec::new(),
            rolling_back: None,
            retry: false,
            from_0_8_8: false,
            trace: crate::telemetry::current_trace()
                .map(|(trace_id, span_id)| TraceRef { trace_id, span_id }),
        }
    }

    /// How long is left at `now` until the deadline `deadline` from the switch passes; zero once it
    /// has (CLT-self-update-deadline-server-fallback §4). A marker without a switch time has the
    /// whole deadline left. A clock stepped back gives no more than the whole deadline.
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
/// (CLT-self-update-deadline-server-fallback §5): the Supervisors the marker records once a reply
/// has come, the Server otherwise. A reply with no Supervisor recorded down names the Server too:
/// the run that rolled back had no reply of its own.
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

/// The terminal status a restarted Client owes the Server (CLT-self-update-commits-via-record): the install necessarily
/// completes in a different process than the one that started it. The outcome of the self-update
/// record (CLT-self-update-state-one-record §3).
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
    /// the process that reports the outcome, which counts it (CLT-agent-reports-and-measures §15).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rolled_back: bool,
    /// Whether the run that failed was the retry, as [`UpdateMarker::retry`] carries it to here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub retry: bool,
    /// When the probation this outcome ends began, as [`UpdateMarker::switched_at`] carries it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switched_at: Option<u64>,
}

impl UpdateOutcome {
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

/// The one retry a rolled-back self-update earns (CLT-self-update-retry-in-record §3): the offer
/// it rolled back, when, and whether the echo of that offer has been withdrawn already. The retry
/// of the self-update record (CLT-self-update-state-one-record §3).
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

/// The echo of a failed self-update (CLT-self-update-echo-in-record §1): the aggregate of
/// the offer, which every start echoes until another offer or a commit drops it. The echo of the
/// self-update record (CLT-self-update-state-one-record §3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateEcho {
    /// The aggregate of the offer that failed (`all_packages_hash`), hex-encoded.
    pub all_packages_hash_hex: String,
}

/// The self-update's state: `self-update.json` in the state directory, in four parts, each absent
/// while it holds nothing (CLT-self-update-state-one-record §1, §3). A probation and an outcome
/// never stand together. A field this version does not know is ignored, so a version rolled back
/// to reads what a later one wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfUpdateRecord {
    /// The marker of a version on probation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probation: Option<UpdateMarker>,
    /// The terminal status the Server is owed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<UpdateOutcome>,
    /// The retry a rollback earned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry: Option<UpdateRetry>,
    /// The aggregate the Client Agent echoes after a failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub echo: Option<UpdateEcho>,
}

impl SelfUpdateRecord {
    /// The aggregate of the echo, decoded; none for an echo that is empty or does not decode.
    #[must_use]
    pub fn echoed(&self) -> Option<Vec<u8>> {
        self.echo
            .as_ref()
            .and_then(|echo| hex::decode(&echo.all_packages_hash_hex).ok())
            .filter(|aggregate| !aggregate.is_empty())
    }

    /// Sets the echo to `aggregate`. Nothing for an empty one, which echoes nothing.
    fn echo(&mut self, aggregate: &[u8]) {
        if !aggregate.is_empty() {
            self.echo = Some(UpdateEcho {
                all_packages_hash_hex: hex::encode(aggregate),
            });
        }
    }

    /// Whether the record holds nothing, and so is no file.
    fn is_empty(&self) -> bool {
        *self == SelfUpdateRecord::default()
    }
}

/// The self-update record in `state_dir`. A missing file, or a missing state directory, is an
/// empty record. A record that does not parse is warned about, naming the file and the error, and
/// removed (CLT-self-update-state-one-record §8).
///
/// # Errors
/// Returns an error when the file is there but cannot be read. It may hold a probation, so nothing
/// is written over it then.
fn read_record(state_dir: &Path) -> Result<SelfUpdateRecord, String> {
    let Some((dir, bytes)) = read_in(state_dir, RECORD_FILE)? else {
        return Ok(SelfUpdateRecord::default());
    };
    match serde_json::from_slice(&bytes) {
        Ok(record) => Ok(record),
        Err(e) => {
            warn!(
                file = %state_dir.join(RECORD_FILE).display(),
                error = %e,
                "the self-update record is unreadable; removing it and starting as without one"
            );
            remove_in(&dir, RECORD_FILE);
            Ok(SelfUpdateRecord::default())
        }
    }
}

/// The self-update record in `state_dir`, as a test reads it.
#[cfg(test)]
#[must_use]
pub fn load_record(state_dir: &Path) -> SelfUpdateRecord {
    read_record(state_dir).expect("the self-update record reads")
}

/// The held state directory and the bytes of its file `name`; none when either is missing.
///
/// # Errors
/// Returns an error when the file is there but cannot be read.
fn read_in(state_dir: &Path, name: &str) -> Result<Option<(HeldDir, Vec<u8>)>, String> {
    let read = HeldDir::open(state_dir).and_then(|dir| {
        dir.read(name, RECORD_LIMIT)
            .map(|bytes| (dir, bytes.to_vec()))
    });
    match read {
        Ok(read) => Ok(Some(read)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => {
            let file = state_dir.join(name);
            warn!(file = %file.display(), error = %e, "cannot read the file; writing nothing over it");
            Err(format!("cannot read {}: {e}", file.display()))
        }
    }
}

/// Removes the file `name` from `dir` and makes the removal durable. A missing file is no error.
fn remove_in(dir: &HeldDir, name: &str) {
    let removed = match dir.remove(name) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    };
    if let Err(e) = removed.and_then(|()| dir.sync()) {
        warn!(file = name, error = %e, "cannot remove the file from the state directory");
    }
}

/// Replaces the self-update record in `state_dir` with `record`, whole: written to a temporary
/// file beside it, synced, renamed over it, and the directory synced. An empty record removes the
/// file (CLT-self-update-state-one-record §2). Only the Client's account may read it
/// (CLT-accounts-network-and-sysusers §21).
///
/// # Errors
/// Returns an error when the record cannot be written; the record on disk is then as it was.
fn store_record(state_dir: &Path, record: &SelfUpdateRecord) -> Result<(), String> {
    let stored = HeldDir::open(state_dir).and_then(|dir| {
        if record.is_empty() {
            match dir.remove(RECORD_FILE) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                other => other?,
            }
        } else {
            let json = serde_json::to_vec_pretty(record).expect("a SelfUpdateRecord serializes");
            dir.write(RECORD_FILE, &json, 0o600)?;
        }
        dir.sync()
    });
    stored.map_err(|e| format!("cannot write the self-update record: {e}"))
}

/// Changes the self-update record in `state_dir` by `change`, in one write, and returns what it
/// holds now. Nothing is written when `change` changes nothing.
///
/// # Errors
/// Returns an error when the record cannot be read or written; the record on disk is then as it
/// was.
fn change_record(
    state_dir: &Path,
    change: impl FnOnce(&mut SelfUpdateRecord),
) -> Result<SelfUpdateRecord, String> {
    let mut record = read_record(state_dir)?;
    let before = record.clone();
    change(&mut record);
    if record != before {
        store_record(state_dir, &record)?;
    }
    Ok(record)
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

/// Appends the audit entry `event` that ends the probation `marker` names, with `reason` where
/// one is given. It names the switch time of that probation. It is not appended when the last
/// self-update entry of the audit record names the same event and switch time: a step a crash
/// cut short writes it once (CLT-self-update-state-one-record §9).
fn record_end(
    state_dir: &Path,
    event: &'static str,
    outcome: &'static str,
    marker: &UpdateMarker,
    reason: Option<&str>,
) {
    if let Some(switched_at) = marker.switched_at {
        let last = crate::audit::last_entry(state_dir, "self_update.");
        if last.is_some_and(|last| last["event"] == event && last["switched_at"] == switched_at) {
            info!(event, "the audit record already ends this self-update");
            return;
        }
    }
    let mut entry = crate::audit::Entry::new(event, outcome).text("version", &marker.version);
    if let Some(reason) = reason {
        entry = entry.text("reason", reason);
    }
    if let Some(switched_at) = marker.switched_at {
        entry = entry.number("switched_at", switched_at);
    }
    crate::audit::record(state_dir, entry);
}

/// The [`SelfUpdater`] on this host (CLT-self-update-commits-via-record): the state directory the record lives in, the key
/// that opens an encrypted archive, the marker this process commits if it is itself a freshly
/// installed version, the deadline that marker has to be committed within
/// (CLT-self-update-deadline-server-fallback), and the floors its own Agent type is held to
/// (PKG-versions-high-water-mark-floor §21).
pub struct Installer {
    state_dir: PathBuf,
    archive_key: Option<crate::locked::Locked<String>>,
    probation: Option<UpdateMarker>,
    probation_deadline: Duration,
    floors: Option<(String, std::sync::Arc<dyn PackageFloors>)>,
    /// The probation this process committed while the write that ends it failed. Each later
    /// call of the port writes it again first, so neither a later install nor a later restart
    /// finds the committed version on probation.
    unwritten_commit: std::sync::Mutex<Option<UpdateMarker>>,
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
            unwritten_commit: std::sync::Mutex::new(None),
        }
    }

    /// Writes the end of a committed probation again, when its first write failed.
    fn write_commit_again(&self) {
        let mut unwritten = self
            .unwritten_commit
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(marker) = unwritten.as_ref() {
            match write_commit(&self.state_dir, marker) {
                Ok(()) => *unwritten = None,
                Err(e) => warn!(error = %e, "cannot record the commit of this Client version yet"),
            }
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
        self.write_commit_again();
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

    fn probation_deadline(&self) -> Option<String> {
        let marker = self.probation.as_ref()?;
        // A start writes the switch time into a marker without one before the run goes on
        // (CLT-self-update-deadline-server-fallback §2).
        let ends = marker
            .switched_at?
            .saturating_add(self.probation_deadline.as_secs());
        let ends = time::OffsetDateTime::from_unix_timestamp(i64::try_from(ends).ok()?).ok()?;
        ends.format(&time::format_description::well_known::Rfc3339)
            .ok()
    }

    fn commit_probation(&mut self) {
        if let Some(marker) = self.probation.take() {
            if !commit(&self.state_dir, &marker) {
                *self
                    .unwritten_commit
                    .get_mut()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(marker);
            }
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
        self.write_commit_again();
        spend_retry(&self.state_dir)
    }

    fn offered(&mut self, aggregate: &[u8]) {
        self.write_commit_again();
        let other = |hex_of: &str| hex::decode(hex_of).ok().as_deref() != Some(aggregate);
        let changed = change_record(&self.state_dir, |record| {
            if record
                .retry
                .as_ref()
                .is_some_and(|retry| other(&retry.all_packages_hash_hex))
            {
                record.retry = None;
            }
            if record
                .echo
                .as_ref()
                .is_some_and(|echo| other(&echo.all_packages_hash_hex))
            {
                record.echo = None;
            }
        });
        if let Err(e) = changed {
            warn!(error = %e, "cannot drop the retry and the echo of an earlier offer");
        }
    }

    fn record_echo(&mut self, aggregate: &[u8]) {
        self.write_commit_again();
        if let Err(e) = change_record(&self.state_dir, |record| record.echo(aggregate)) {
            warn!(error = %e, "cannot record the echo of the failed self-update; a restart loses it");
        }
    }
}

/// Installs a verified artifact as a new version of *this Client* and points `current` at it
/// (CLT-self-update-commits-via-record).
///
/// `healthy` names the Supervisors whose Agent reported healthy at the switch, for the marker
/// (CLT-self-update-commits-via-record §7).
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
    // A probation that stands refuses the install before anything is staged
    // (CLT-self-update-state-one-record §4). The switch asks again, where it writes.
    probation_stands(&read_record(state_dir)?, version)?;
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
        running_dir,
        new_dir.clone(),
        version,
        package_hash,
        all_packages_hash,
        healthy,
    );
    switch(state_dir, &held, marker)?;
    crate::audit::record(
        state_dir,
        crate::audit::Entry::new("self_update.staged", "staged").text("version", version),
    );
    info!(version = %version, dir = %new_dir.display(), "staged a new Client version; restarting into it");
    drop(update);
    Ok(SelfInstall::Staged)
}

/// Writes `marker` as the probation of the self-update record, and then points `current` of
/// `held` at the version it names (CLT-self-update-commits-via-record §7).
///
/// - One write sets the probation and drops any outcome. The retry and the echo stay
///   (CLT-self-update-state-one-record §4).
/// - The probation is marked as the retry when the record's retry is spent and names its offer's
///   aggregate (CLT-self-update-retry-in-record §7).
/// - While a probation stands, it writes nothing and fails, and `current` stays.
///
/// The record is written *before* the switch: a crash between the two leaves a probation naming a
/// switch that did not happen, which the next start resolves by pointing at what it names.
fn switch(state_dir: &Path, held: &HeldLayout, mut marker: UpdateMarker) -> Result<(), String> {
    let mut record = read_record(state_dir)?;
    probation_stands(&record, &marker.version)?;
    marker.retry = record.retry.as_ref().is_some_and(|retry| {
        retry.spent && retry.all_packages_hash_hex == marker.all_packages_hash_hex
    });
    let new_dir = marker.new_dir.clone();
    record.probation = Some(marker);
    record.outcome = None;
    store_record(state_dir, &record)?;
    held.set_current(&new_dir)
}

/// Refuses the install of `version` while `record` holds a probation: it writes nothing then
/// (CLT-self-update-state-one-record §4).
///
/// # Errors
/// Returns why, naming the version on probation.
fn probation_stands(record: &SelfUpdateRecord, version: &str) -> Result<(), String> {
    match &record.probation {
        Some(standing) => Err(format!(
            "the self-update to {} is still on probation; installing {version} waits until it ends",
            standing.version
        )),
        None => Ok(()),
    }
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
/// What this process should do about an update in flight — called once, before the daemon body —
/// and the self-update record as the start leaves it. `deadline` is how long a version on
/// probation has from the switch (CLT-self-update-deadline-server-fallback §1).
///
/// The start reads the record once: [`hand_over`] takes the outcome, the retry and the echo from
/// the record returned here (CLT-self-update-state-one-record §5).
///
/// # Errors
/// Returns an error when a rollback is needed and the pointer cannot be moved, which leaves the
/// host running a version its own marker says is failing, and when the record of a probation
/// cannot be written.
pub fn on_start(
    state_dir: &Path,
    deadline: Duration,
) -> Result<(Startup, SelfUpdateRecord), String> {
    on_start_as(
        state_dir,
        &layout::running_exe()?,
        fleet_core::version::current(),
        deadline,
        unix_now(),
    )
}

/// The marker 0.8.8 left in `state_dir`, if any. One that does not parse is warned about and
/// removed, as 0.8.8 itself does.
///
/// # Errors
/// Returns an error when the marker is there but cannot be read.
fn marker_of_0_8_8(state_dir: &Path) -> Result<Option<UpdateMarker>, String> {
    let Some((dir, bytes)) = read_in(state_dir, MARKER_OF_0_8_8)? else {
        return Ok(None);
    };
    Ok(match serde_json::from_slice(&bytes) {
        Ok(marker) => Some(marker),
        Err(e) => {
            warn!(
                file = %state_dir.join(MARKER_OF_0_8_8).display(),
                error = %e,
                "the update marker of 0.8.8 is unreadable; removing it"
            );
            remove_in(&dir, MARKER_OF_0_8_8);
            None
        }
    })
}

/// [`on_start`] for the process running `exe` at `running_version`, at `now` in Unix seconds.
fn on_start_as(
    state_dir: &Path,
    exe: &Path,
    running_version: &str,
    deadline: Duration,
    now: u64,
) -> Result<(Startup, SelfUpdateRecord), String> {
    // A record that cannot be read may hold a probation: the start then decides and writes
    // nothing, and ends.
    let mut record = read_record(state_dir)?;
    // The marker 0.8.8 left is the newer fact: it becomes the probation, whatever the record
    // holds, and goes once the record holds it (CLT-self-update-state-one-record §6).
    if let Some(mut marker) = marker_of_0_8_8(state_dir)? {
        marker.from_0_8_8 = true;
        // Read again after a crash before its removal, it is the same probation, switched when
        // the first start read it.
        let first_read = record
            .probation
            .as_ref()
            .filter(|earlier| {
                earlier.from_0_8_8
                    && earlier.new_dir == marker.new_dir
                    && earlier.version == marker.version
            })
            .and_then(|earlier| earlier.switched_at);
        marker.switched_at = marker.switched_at.or(first_read).or(Some(now));
        record.probation = Some(marker);
        record.outcome = None;
        store_record(state_dir, &record)?;
        if let Ok(dir) = HeldDir::open(state_dir) {
            remove_in(&dir, MARKER_OF_0_8_8);
        }
    }
    let Some(mut marker) = record.probation.clone() else {
        // Nothing in flight — but an outcome may still be owed from the run that finished one.
        let startup = record.outcome.clone().map_or(Startup::Ordinary, |outcome| {
            Startup::Outcome(outcome.into())
        });
        return Ok((startup, record));
    };
    marker.attempts += 1;

    let running_dir = Layout::enclosing(exe).map(|(_, dir)| dir);
    let is_new_version = took_over(running_version, running_dir.as_deref(), &marker);

    if let Some(reason) = marker.rolling_back.clone() {
        // A rollback was decided, and the run that decided it stopped before it finished. The
        // start ends it with the recorded cause, and decides nothing again.
        if is_new_version {
            // `current` may still name this version: the rollback is done again.
            roll_back(state_dir, exe, record, &marker, reason)?;
            return Ok((
                Startup::RolledBack(marker.into()),
                SelfUpdateRecord::default(),
            ));
        }
        warn!(
            reason,
            "a rollback of the Client was cut short; reporting it"
        );
        record_end(
            state_dir,
            "self_update.rolled_back",
            "rolled_back",
            &marker,
            Some(&reason),
        );
        let outcome = finish(state_dir, &mut record, &marker, Some(reason), true);
        return Ok((Startup::Outcome(outcome.into()), record));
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
        record_end(
            state_dir,
            "self_update.failed",
            "failed",
            &marker,
            Some(&reason),
        );
        let outcome = finish(state_dir, &mut record, &marker, Some(reason), false);
        return Ok((Startup::Outcome(outcome.into()), record));
    }

    // A marker an older Client wrote names no switch: the deadline counts from this start
    // (CLT-self-update-deadline-server-fallback §2), and the write below keeps it for the next one.
    marker.switched_at.get_or_insert(now);

    if marker.attempts > MAX_ATTEMPTS {
        let reason = format!(
            "the new version {} did not stay up after {MAX_ATTEMPTS} attempts",
            marker.version
        );
        roll_back(state_dir, exe, record, &marker, reason)?;
        return Ok((
            Startup::RolledBack(marker.into()),
            SelfUpdateRecord::default(),
        ));
    }
    // A start past the deadline rolls back as a start past its attempts does
    // (CLT-self-update-deadline-server-fallback §3).
    if marker.deadline_left(deadline, now).is_zero() {
        let reason = past_deadline(&marker, deadline);
        roll_back(state_dir, exe, record, &marker, reason)?;
        return Ok((
            Startup::RolledBack(marker.into()),
            SelfUpdateRecord::default(),
        ));
    }

    // One write counts the attempt and sets a missing switch time
    // (CLT-self-update-state-one-record §4).
    record.probation = Some(marker.clone());
    store_record(state_dir, &record)?;
    info!(
        version = %marker.version,
        attempt = marker.attempts,
        "running a freshly installed Client version on probation"
    );
    Ok((Startup::OnProbation(marker.into()), record))
}

/// Points `current` back at the version before the one `marker` names, for `reason`, and records
/// the outcome the previous version reports: failed, counted as a rollback. `record` is the
/// self-update record as it stands.
///
/// - One write records `reason` in the probation before the pointer moves, so a crash in between
///   loses neither the cause nor the retry (CLT-self-update-state-one-record §4).
/// - The process that moves the pointer appends `self_update.rolled_back`
///   (CLT-self-update-state-one-record §9).
/// - One write then ends the probation.
/// - A probation that came from the marker of 0.8.8 leaves the outcome 0.8.8 reads before the
///   pointer moves, and the record goes once it has moved (CLT-self-update-state-one-record §7).
///
/// # Errors
/// Returns an error when `exe` is not in an install layout or the pointer cannot be moved.
fn roll_back(
    state_dir: &Path,
    exe: &Path,
    mut record: SelfUpdateRecord,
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
    record.probation = Some(marker.clone());
    if let Err(e) = store_record(state_dir, &record) {
        // The rollback goes ahead: a version past its bar must not stay current for a record.
        warn!(error = %e, "cannot record the rollback in the self-update record");
    }
    if marker.from_0_8_8 {
        if let Err(e) = store_outcome_of_0_8_8(state_dir, &marker, &reason) {
            warn!(error = %e, "cannot leave 0.8.8 the outcome of the rollback");
        }
    }
    layout.set_current(&marker.previous_dir)?;
    crate::telemetry::failed(&span, &reason);
    record_end(
        state_dir,
        "self_update.rolled_back",
        "rolled_back",
        &marker,
        Some(&reason),
    );
    if marker.from_0_8_8 {
        // 0.8.8 reads none of the record.
        if let Err(e) = store_record(state_dir, &SelfUpdateRecord::default()) {
            warn!(error = %e, "cannot remove the self-update record after a rollback to 0.8.8");
        }
    } else {
        finish(state_dir, &mut record, &marker, Some(reason), true);
    }
    Ok(())
}

/// Writes `update-outcome.json` as 0.8.8 reads it: the rollback of `marker` for `reason`
/// (CLT-self-update-state-one-record §7). Without it, 0.8.8 starts as an ordinary run, echoes
/// nothing, and is offered the version it rolled back from again.
///
/// # Errors
/// Returns an error when the file cannot be written.
fn store_outcome_of_0_8_8(
    state_dir: &Path,
    marker: &UpdateMarker,
    reason: &str,
) -> Result<(), String> {
    let outcome = serde_json::json!({
        "version": marker.version,
        "package_hash_hex": marker.package_hash_hex,
        "all_packages_hash_hex": marker.all_packages_hash_hex,
        "error": reason,
        "rolled_back": true,
    });
    let json = serde_json::to_vec_pretty(&outcome).expect("an outcome serializes");
    HeldDir::open(state_dir)
        .and_then(|dir| {
            dir.write(OUTCOME_OF_0_8_8, &json, 0o600)?;
            dir.sync()
        })
        .map_err(|e| format!("cannot write {OUTCOME_OF_0_8_8}: {e}"))
}

/// Waits out what is `left` of the deadline of this run on probation, and resolves when it passes
/// before a reply committed the version (CLT-self-update-deadline-server-fallback §4). Once a reply
/// has committed it, it never resolves: the watch has ended.
pub async fn watch_deadline(watch: super::ProbationWatch, left: Duration) {
    tokio::time::sleep(left).await;
    if !watch.pass() {
        std::future::pending::<()>().await;
    }
}

/// Records in the probation of a run that the Server replied, once `replied` says so, and the
/// named Supervisors `unhealthy` (CLT-self-update-deadline-server-fallback §5). A reply stays
/// recorded across restarts. One write records it, and only when what it records changes
/// (CLT-self-update-state-one-record §4).
///
/// # Errors
/// Returns an error when the record cannot be written.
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
    change_record(state_dir, |record| record.probation = Some(marker.clone())).map(drop)
}

/// Rolls a run on probation back whose deadline passed before a reply committed it: `current`
/// points at the previous version, and the outcome names the deadline
/// (CLT-self-update-deadline-server-fallback §4, §5). The run then ends with the update's exit
/// code.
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
        // The rollback goes ahead whatever the record says; one that cannot be read is replaced.
        read_record(state_dir).unwrap_or_default(),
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

/// Declares the version this process runs good: the probation goes, and the Server is owed
/// `Installed`. Called once the Client is up and has reached the Server. Returns whether the
/// record says so now; when not, the caller writes it again ([`Installer`]).
pub fn commit(state_dir: &Path, marker: &UpdateMarker) -> bool {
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
    // On the audit record before the write that ends the probation: a crash in between commits
    // again at the next start, and the entry is not written twice
    // (CLT-self-update-state-one-record §9).
    record_end(
        state_dir,
        "self_update.committed",
        "committed",
        marker,
        None,
    );
    let written = write_commit(state_dir, marker);
    crate::telemetry::count_self_update(crate::telemetry::UpdateResult::Committed);
    info!(version = %marker.version, "the new Client version committed itself");
    if let Err(e) = &written {
        warn!(error = %e, "cannot record the commit yet; the run writes it again");
    }
    written.is_ok()
}

/// The write that ends the committed probation `marker` names. It drops any retry
/// (CLT-self-update-retry-in-record §6) and any echo (CLT-self-update-echo-in-record §3).
///
/// # Errors
/// Returns an error when the record cannot be read or written.
fn write_commit(state_dir: &Path, marker: &UpdateMarker) -> Result<(), String> {
    let mut record = read_record(state_dir)?;
    ended(&mut record, marker, None, false);
    store_record(state_dir, &record)
}

/// Ends the probation `marker` names in `record`, by one write: the probation goes, and the outcome
/// the Server is owed — failed when `error` says why — is set (CLT-self-update-state-one-record
/// §4).
///
/// - A failure sets the echo of the offer in the same write, so no crash leaves the failure
///   reported and the echo lost (CLT-self-update-echo-in-record §1).
/// - A commit drops the retry and the echo in the same write
///   (CLT-self-update-echo-in-record §3, §5, CLT-self-update-retry-in-record §6).
///
/// The outcome is handed back rather than read back from disk, because the write can fail, and
/// the outcome is still this run's to report.
fn finish(
    state_dir: &Path,
    record: &mut SelfUpdateRecord,
    marker: &UpdateMarker,
    error: Option<String>,
    rolled_back: bool,
) -> UpdateOutcome {
    let outcome = ended(record, marker, error, rolled_back);
    if let Err(e) = store_record(state_dir, record) {
        warn!(error = %e, "cannot record the self-update outcome; the Server will not hear it");
    }
    outcome
}

/// `record` as the end of the probation `marker` names leaves it, and the outcome it sets: what
/// [`finish`] writes.
fn ended(
    record: &mut SelfUpdateRecord,
    marker: &UpdateMarker,
    error: Option<String>,
    rolled_back: bool,
) -> UpdateOutcome {
    let outcome = UpdateOutcome {
        version: marker.version.clone(),
        package_hash_hex: marker.package_hash_hex.clone(),
        all_packages_hash_hex: marker.all_packages_hash_hex.clone(),
        error,
        rolled_back,
        retry: marker.retry,
        switched_at: marker.switched_at,
    };
    record.probation = None;
    record.outcome = Some(outcome.clone());
    if outcome.error.is_some() {
        if let Ok(aggregate) = hex::decode(&marker.all_packages_hash_hex) {
            record.echo(&aggregate);
        }
    } else {
        record.retry = None;
        record.echo = None;
    }
    outcome
}

/// What a start holds once it has handed on the outcome: the retry that stands, and the echo of a
/// failed self-update (CLT-self-update-state-one-record §5).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Held {
    /// The retry that stands, while the retry is on.
    pub retry: Option<UpdateRetry>,
    /// The aggregate the Client Agent echoes from its first report
    /// (CLT-self-update-echo-in-record §2).
    pub echo: Option<Vec<u8>>,
}

/// Hands on the outcome of `record`, the self-update record as [`on_start`] left it, at `now` in
/// Unix seconds. One write drops the outcome; a rollback that earns a retry sets the retry in the
/// same write (CLT-self-update-state-one-record §4). Nothing is written when no outcome stands.
///
/// `delay` is `[packages] rollback_retry_secs`; `None` turns the retry off, and no retry is
/// earned or held (CLT-self-update-retry-in-record §1 to §3):
///
/// - A rollback of an offer with no retry recorded earns one, unspent, at `now`.
/// - A rollback of the retry is final, and earns none: the outcome says it was the retry, or the
///   recorded retry names its offer (CLT-self-update-retry-in-record §5, §8).
/// - Any other outcome earns none: a failed check, signature or probe fails the same way again.
#[must_use]
pub fn hand_over(
    state_dir: &Path,
    mut record: SelfUpdateRecord,
    delay: Option<Duration>,
    now: u64,
) -> Held {
    let echo = record.echoed();
    let Some(reported) = record.outcome.take() else {
        return Held {
            retry: record.retry.filter(|_| delay.is_some()),
            echo,
        };
    };
    let earned = delay.and_then(|_| earned_retry(&reported, record.retry.as_ref(), now));
    if let Some(earned) = &earned {
        record.retry = Some(earned.clone());
    }
    if let Err(e) = store_record(state_dir, &record) {
        warn!(error = %e, "cannot hand on the self-update outcome; the next start reports it again");
        if earned.is_some() {
            // Without the record a restart would not know of the retry: none is taken.
            return Held { retry: None, echo };
        }
    }
    if let Some(earned) = &earned {
        info!(
            version = %reported.version,
            hash = %earned.all_packages_hash_hex,
            "the rolled-back self-update is tried once more after the delay"
        );
    }
    Held {
        retry: record.retry.filter(|_| delay.is_some()),
        echo,
    }
}

/// The retry the reported outcome `reported` earns, given the retry `recorded`, at `now`.
fn earned_retry(
    reported: &UpdateOutcome,
    recorded: Option<&UpdateRetry>,
    now: u64,
) -> Option<UpdateRetry> {
    if !reported.rolled_back
        || reported.error.is_none()
        || reported.all_packages_hash_hex.is_empty()
    {
        return None;
    }
    if reported.retry
        || recorded
            .is_some_and(|retry| retry.all_packages_hash_hex == reported.all_packages_hash_hex)
    {
        info!(
            version = %reported.version,
            "the retried self-update rolled back again; the Server is not asked for it again"
        );
        return None;
    }
    Some(UpdateRetry {
        all_packages_hash_hex: reported.all_packages_hash_hex.clone(),
        rolled_back_at: now,
        spent: false,
    })
}

/// Waits out what is `left` of the delay of a retry, then tells the run it is due
/// (CLT-self-update-retry-in-record §4).
pub async fn watch_retry(watch: RetryWatch, left: Duration) {
    tokio::time::sleep(left).await;
    watch.due();
}

/// Marks the recorded retry spent and drops the echo, in one write, and says whether the record
/// holds it so now (CLT-self-update-state-one-record §4). False when there is none, or the write
/// fails: the echo then stays recorded, and a restart withdraws it again.
fn spend_retry(state_dir: &Path) -> bool {
    let mut record = match read_record(state_dir) {
        Ok(record) => record,
        Err(e) => {
            warn!(error = %e, "cannot mark the retry spent; the echo stays");
            return false;
        }
    };
    let Some(retry) = record.retry.as_mut() else {
        return false;
    };
    retry.spent = true;
    let aggregate = retry.all_packages_hash_hex.clone();
    record.echo = None;
    match store_record(state_dir, &record) {
        Ok(()) => {
            crate::audit::record(
                state_dir,
                crate::audit::Entry::new("self_update.retried", "retried")
                    .text("all_packages_hash", &aggregate),
            );
            true
        }
        Err(e) => {
            warn!(error = %e, "cannot mark the retry spent; the echo stays");
            false
        }
    }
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
            from_0_8_8: false,
        }
    }

    const DEADLINE: Duration = Duration::from_secs(1_800);
    const DELAY: Option<Duration> = Some(Duration::from_secs(21_600));

    /// The update from `previous_dir` to `new_dir` beneath `root`, each with a binary, and
    /// `current` pointing at the new one; no record is written. Returns the marker, the layout,
    /// and the new version's binary.
    fn laid_out(root: &Path, state: &Path) -> (UpdateMarker, Layout, PathBuf) {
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
        let exe = marker.new_dir.join(BINARY_FILENAME);
        (marker, layout, exe)
    }

    /// [`laid_out`], with the marker stored as the probation of the record in `state`.
    fn switched(root: &Path, state: &Path) -> (UpdateMarker, Layout, PathBuf) {
        let (marker, layout, exe) = laid_out(root, state);
        store_probation(state, &marker);
        (marker, layout, exe)
    }

    /// Stores a record in `state` that holds `marker` as its probation and nothing else.
    fn store_probation(state: &Path, marker: &UpdateMarker) {
        let record = SelfUpdateRecord {
            probation: Some(marker.clone()),
            ..SelfUpdateRecord::default()
        };
        store_record(state, &record).expect("store");
    }

    /// What a start of `exe` at `version` finds in `state` at `now`.
    fn start(state: &Path, exe: &Path, version: &str, now: u64) -> Startup {
        on_start_as(state, exe, version, DEADLINE, now)
            .expect("start")
            .0
    }

    fn record_path(state: &Path) -> PathBuf {
        state.join(RECORD_FILE)
    }

    /// The marker 0.8.8 writes before its switch, for the update `marker` names.
    fn marker_as_0_8_8_writes(marker: &UpdateMarker) -> serde_json::Value {
        serde_json::json!({
            "previous_dir": marker.previous_dir,
            "new_dir": marker.new_dir,
            "version": marker.version,
            "package_hash_hex": marker.package_hash_hex,
            "all_packages_hash_hex": marker.all_packages_hash_hex,
            "attempts": marker.attempts,
            "trace": null,
        })
    }

    /// The self-update record is the Client's alone, `0600`: the state directory it lies in is
    /// passed through by the process account's group where one is registered. So is the outcome
    /// a rollback leaves 0.8.8.
    /// Verifies: CLT-accounts-network-and-sysusers, CLT-self-update-state-one-record
    #[cfg(unix)]
    #[test]
    fn the_self_update_record_is_owner_only() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let written = marker(dir.path(), 1);
        store_probation(dir.path(), &written);
        let mode = |path: &Path| {
            std::fs::metadata(path)
                .expect("metadata")
                .permissions()
                .mode()
                & 0o7777
        };
        assert_eq!(mode(&record_path(dir.path())), 0o600);
        finish(
            dir.path(),
            &mut load_record(dir.path()),
            &written,
            None,
            false,
        );
        assert_eq!(mode(&record_path(dir.path())), 0o600);
        store_outcome_of_0_8_8(dir.path(), &written, "a reason").expect("the outcome of 0.8.8");
        assert_eq!(mode(&dir.path().join(OUTCOME_OF_0_8_8)), 0o600);
    }

    /// A write the Client cannot finish leaves the record as it was: it never writes the record in
    /// place, but beside it, and renames. A temporary file that a crash left beside the record is
    /// not read: the start reads the record.
    /// Verifies: CLT-self-update-state-one-record
    #[cfg(unix)]
    #[test]
    fn a_write_cut_short_before_the_rename_leaves_the_record_as_it_was() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let before = std::fs::read(record_path(&state)).expect("the record");
        let temporary = state.join(format!("{RECORD_FILE}~"));

        // A directory at the temporary name fails the write before its rename.
        std::fs::create_dir(&temporary).expect("a blocker");
        std::fs::write(temporary.join("content"), b"").expect("content");
        assert!(on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_001).is_err());
        assert_eq!(
            std::fs::read(record_path(&state)).expect("the record stays"),
            before,
            "the record is as it was"
        );
        std::fs::remove_dir_all(&temporary).expect("the blocker");

        // What a crash during the write leaves: a part of a record at the temporary name.
        std::fs::write(&temporary, b"{\"probation\": {\"previous_dir\"").expect("a torn write");
        let startup = start(&state, &exe, "2.0.0", 1_001);
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.attempts == marker.attempts + 1),
            "{startup:?}"
        );
    }

    /// A record that does not parse is removed, and the start runs as without one. A record that
    /// parses round-trips.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn an_unreadable_record_is_removed_and_the_start_is_ordinary() {
        let dir = tempfile::tempdir().expect("tempdir");
        let written = SelfUpdateRecord {
            probation: Some(marker(dir.path(), 1)),
            retry: Some(UpdateRetry {
                all_packages_hash_hex: "ef01".to_string(),
                rolled_back_at: 1_000,
                spent: false,
            }),
            echo: Some(UpdateEcho {
                all_packages_hash_hex: "ef01".to_string(),
            }),
            outcome: None,
        };
        store_record(dir.path(), &written).expect("store");
        assert_eq!(load_record(dir.path()), written);

        // A record that cannot be parsed would keep a Client on probation forever.
        std::fs::write(record_path(dir.path()), "not json").expect("corrupt");
        let (startup, record) =
            on_start_as(dir.path(), Path::new("/nowhere"), "1.0.0", DEADLINE, 1_000)
                .expect("start");
        assert_eq!(startup, Startup::Ordinary);
        assert_eq!(record, SelfUpdateRecord::default());
        assert!(
            !record_path(dir.path()).exists(),
            "the unreadable record is removed, not left to be read again"
        );
    }

    /// A record a later version wrote, with fields this version does not know, still reads: in
    /// the record, in each of its parts, and in the probation.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_record_with_a_field_it_does_not_know_still_reads() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut later = serde_json::to_value(SelfUpdateRecord {
            probation: Some(marker(dir.path(), 1)),
            retry: Some(UpdateRetry {
                all_packages_hash_hex: "ef01".to_string(),
                rolled_back_at: 1_000,
                spent: true,
            }),
            echo: Some(UpdateEcho {
                all_packages_hash_hex: "ef02".to_string(),
            }),
            outcome: None,
        })
        .expect("serialize");
        later["a_later_part"] = serde_json::json!({ "anything": 1 });
        later["probation"]["a_later_field"] = serde_json::json!(true);
        later["retry"]["a_later_field"] = serde_json::json!("x");
        later["echo"]["a_later_field"] = serde_json::json!([]);
        std::fs::write(record_path(dir.path()), later.to_string()).expect("write");

        let record = load_record(dir.path());
        assert_eq!(record.probation, Some(marker(dir.path(), 1)));
        assert_eq!(record.echoed(), Some(vec![0xef, 0x02]));
        assert!(record.retry.is_some_and(|retry| retry.spent));
        assert!(record_path(dir.path()).exists(), "the record stays");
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
        store_probation(dir.path(), &written);
        assert_eq!(load_record(dir.path()).probation, Some(written));

        // A marker an older Client wrote: every field but this one.
        let older = serde_json::json!({
            "previous_dir": dir.path().join("previous"),
            "new_dir": dir.path().join("new"),
            "version": "9.9.9",
            "package_hash_hex": "abcd",
            "attempts": 1,
        });
        std::fs::write(dir.path().join(MARKER_OF_0_8_8), older.to_string()).expect("write");
        let loaded = marker_of_0_8_8(dir.path())
            .expect("readable")
            .expect("a marker without a trace still loads");
        assert_eq!(loaded.trace, None);
        assert_eq!(loaded.version, "9.9.9");
    }

    /// A crafted Server offer whose `version` carries `..` or a path separator must be refused
    /// before it is ever turned into a directory name — otherwise the staged binary lands outside
    /// `versions/` and `current` is pointed at it. The refusal happens ahead of the layout check,
    /// so it holds even where this test binary does not run from an install layout.
    /// Verifies: CLT-self-update-commits-via-record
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
    /// Verifies: CLT-self-update-commits-via-record, PKG-versions-high-water-mark-floor, Q-6
    /// Verifies: SRV-deployments-and-pinned-rollouts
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

    /// The probation written before the switch names the Supervisors that were healthy then, and a
    /// marker an older Client wrote names none.
    /// Verifies: CLT-self-update-commits-via-record
    #[test]
    fn the_marker_names_the_supervisors_healthy_at_the_switch() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = root.path().join("state");
        let (previous, _, _) = laid_out(root.path(), &state);
        let healthy = ["otelcol".to_string(), "telegraf".to_string()];
        let marker = UpdateMarker::at_switch(
            previous.previous_dir.clone(),
            previous.new_dir.clone(),
            "2.0.0",
            b"\xab",
            b"\xef",
            &healthy,
        );

        let held = Layout::new(root.path()).hold().expect("hold");
        switch(&state, &held, marker).expect("switch");
        let written = load_record(&state)
            .probation
            .expect("the probation is written");
        assert_eq!(written.supervisors, healthy);

        let older = serde_json::json!({
            "previous_dir": root.path().join("previous"),
            "new_dir": root.path().join("new"),
            "version": "9.9.9",
            "package_hash_hex": "abcd",
            "attempts": 1,
        });
        std::fs::write(state.join(MARKER_OF_0_8_8), older.to_string()).expect("write");
        let loaded = marker_of_0_8_8(&state)
            .expect("readable")
            .expect("a marker without Supervisors still loads");
        assert!(loaded.supervisors.is_empty(), "the reply alone commits it");
    }

    /// An install while a probation stands writes nothing and fails: the record keeps the
    /// probation it holds, and `current` stays where it points (finding 2 of the self-update
    /// review).
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn an_install_over_a_standing_probation_writes_nothing() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = root.path().join("state");
        let (standing, layout, exe) = switched(root.path(), &state);
        let before = std::fs::read(record_path(&state)).expect("the record");
        let other = root.path().join("versions/opamp-client-3.0.0-ccccccc");
        std::fs::create_dir_all(&other).expect("another version");
        let second = UpdateMarker::at_switch(
            standing.new_dir.clone(),
            other,
            "3.0.0",
            b"\x12",
            b"\x34",
            &[],
        );

        let held = layout.hold().expect("hold");
        let refused = switch(&state, &held, second).expect_err("a probation stands");
        assert!(
            refused.contains("2.0.0") && refused.contains("probation"),
            "{refused}"
        );
        assert_eq!(
            std::fs::read(record_path(&state)).expect("the record"),
            before
        );
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&standing.new_dir).expect("the version on probation"),
        );
        let startup = start(&state, &exe, "2.0.0", 1_001);
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.version == "2.0.0"),
            "{startup:?}"
        );
    }

    /// The switch drops an outcome an earlier update left unreported, in the write that sets the
    /// probation. The leftover cannot take the new version off probation (note 6 of the review of
    /// the fixes). The retry and the echo stay.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn the_switch_drops_an_outcome_left_from_an_earlier_update() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = root.path().join("state");
        let (marker, layout, exe) = laid_out(root.path(), &state);
        // The outcome a run left in the record for the same version, with a retry and an echo.
        let leftover = UpdateOutcome {
            version: marker.version.clone(),
            package_hash_hex: marker.package_hash_hex.clone(),
            all_packages_hash_hex: marker.all_packages_hash_hex.clone(),
            error: None,
            rolled_back: false,
            retry: false,
            switched_at: Some(10),
        };
        let retry = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 10,
            spent: true,
        };
        let echo = UpdateEcho {
            all_packages_hash_hex: "ef02".to_string(),
        };
        store_record(
            &state,
            &SelfUpdateRecord {
                outcome: Some(leftover),
                retry: Some(retry.clone()),
                echo: Some(echo.clone()),
                probation: None,
            },
        )
        .expect("store");

        let held = layout.hold().expect("hold");
        switch(&state, &held, marker.clone()).expect("switch");
        let record = load_record(&state);
        assert_eq!(record.outcome, None);
        assert_eq!(record.retry, Some(retry));
        assert_eq!(record.echo, Some(echo));

        let startup = start(&state, &exe, "2.0.0", 1_001);
        assert!(matches!(startup, Startup::OnProbation(_)), "{startup:?}");
    }

    #[test]
    fn an_ordinary_start_finds_nothing_to_do() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            on_start(dir.path(), DEADLINE).expect("start"),
            (Startup::Ordinary, SelfUpdateRecord::default())
        );
    }

    /// Verifies: CLT-self-update-commits-via-record
    #[test]
    fn committing_replaces_the_marker_with_an_installed_outcome() {
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = marker(dir.path(), 1);
        store_probation(dir.path(), &marker);

        commit(dir.path(), &marker);
        let record = load_record(dir.path());
        assert_eq!(record.probation, None, "no longer on probation");
        let outcome = record.outcome.expect("an outcome is owed");
        assert_eq!(outcome.version, "2.0.0");
        assert_eq!(outcome.error, None, "committing reports Installed");
        assert_eq!(
            outcome.all_packages_hash_hex, "ef01",
            "the offer's aggregate reaches the process that reports the outcome"
        );

        // The next start reports it, then it is gone.
        let (startup, record) = on_start(dir.path(), DEADLINE).expect("start");
        assert!(matches!(startup, Startup::Outcome(_)));
        let _ = hand_over(dir.path(), record, DELAY, 2_000);
        assert_eq!(
            on_start(dir.path(), DEADLINE).expect("start").0,
            Startup::Ordinary
        );
    }

    /// SRV-deployments-and-pinned-rollouts: the directory a process runs from says which version was *pointed at*; only the
    /// binary says which one came up. A commit that trusted the pointer would report a version this
    /// host does not run, and the fleet would then hold the package back over a claim the program
    /// denies — the state SRV-deployments-and-pinned-rollouts is about, created by the very mechanism meant to end it.
    /// Verifies: CLT-self-update-commits-via-record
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
    /// Verifies: CLT-self-update-commits-via-record
    #[test]
    fn the_old_version_finding_a_marker_reports_the_update_as_failed() {
        let dir = tempfile::tempdir().expect("tempdir");
        // `new_dir` is a path this test binary certainly does not run from.
        store_probation(dir.path(), &marker(dir.path(), 0));

        let startup = on_start(dir.path(), DEADLINE).expect("start").0;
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
        assert_eq!(load_record(dir.path()).probation, None);
    }

    /// A new version that does not stay up is rolled back: after its last attempt `current` points
    /// at the previous version again, and the Server is owed `InstallFailed` with the reason. The
    /// attempts before it run on probation.
    /// Verifies: CLT-self-update-commits-via-record, G-10, G-11
    #[test]
    fn a_new_version_that_does_not_stay_up_is_rolled_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = switched(&dir.path().join("install"), &state);

        for attempt in 1..=MAX_ATTEMPTS {
            let startup = start(&state, &exe, "2.0.0", 1_000);
            assert!(
                matches!(&startup, Startup::OnProbation(m) if m.attempts == attempt),
                "attempt {attempt}: {startup:?}"
            );
        }
        let startup = start(&state, &exe, "2.0.0", 1_000);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
            "current points back at the previous version"
        );
        let record = load_record(&state);
        assert_eq!(record.probation, None);
        let owed = record.outcome.expect("an outcome is owed");
        assert_eq!(owed.version, "2.0.0");
        assert!(
            owed.error
                .as_deref()
                .is_some_and(|e| e.contains("did not stay up")),
            "{owed:?}"
        );

        // The previous version comes up next and reports the failure.
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = start(&state, &previous, "1.0.0", 1_000);
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.error.is_some()),
            "{startup:?}"
        );
    }

    /// A rollback is on the Client's audit record, with the version it rolled back, why, and the
    /// switch time of the probation it ends.
    /// Verifies: SEC-client-audit-record-chained
    #[test]
    fn a_rollback_is_on_the_audit_record() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _, exe) = switched(&dir.path().join("install"), &state);
        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();

        let startup = start(&state, &exe, "2.0.0", past);

        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let entries = crate::audit::entries(&state);
        let rollback = entries
            .iter()
            .find(|entry| entry["event"] == "self_update.rolled_back")
            .unwrap_or_else(|| panic!("no rollback on the record: {entries:#?}"));
        assert_eq!(rollback["version"], "2.0.0");
        assert_eq!(rollback["agent"], crate::audit::CLIENT);
        assert_eq!(rollback["switched_at"], 1_000);
        assert!(
            rollback["reason"]
                .as_str()
                .is_some_and(|reason| reason.contains("1800 s")),
            "{rollback}"
        );
    }

    /// A start that finds the deadline from the switch passed points `current` back and exits, as a
    /// start past its attempts does, though the version has used one attempt only.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn a_start_past_the_deadline_points_current_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = switched(&dir.path().join("install"), &state);
        let switched_at = marker.switched_at.expect("the switch time");

        // A restart within the deadline proceeds on probation, and the deadline still counts from
        // the switch the marker records.
        let within = switched_at + DEADLINE.as_secs() - 1;
        let startup = start(&state, &exe, "2.0.0", within);
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.switched_at == Some(switched_at)),
            "{startup:?}"
        );

        let past = switched_at + DEADLINE.as_secs();
        let startup = start(&state, &exe, "2.0.0", past);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
            "current points back at the previous version"
        );
        let record = load_record(&state);
        assert_eq!(record.probation, None);
        let owed = record.outcome.expect("an outcome is owed");
        assert!(owed.rolled_back, "{owed:?}");
    }

    /// A marker an older Client wrote names no switch. The first start writes its own time into
    /// it, and the deadline counts from there on every later start.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn a_marker_without_a_switch_time_gets_one_on_start() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        marker.switched_at = None;
        store_probation(&state, &marker);

        let first = 50_000;
        let startup = start(&state, &exe, "2.0.0", first);
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.switched_at == Some(first)),
            "{startup:?}"
        );
        assert_eq!(
            load_record(&state)
                .probation
                .expect("the probation stays")
                .switched_at,
            Some(first),
            "the time is written into the record"
        );

        let later = first + 60;
        let startup = start(&state, &exe, "2.0.0", later);
        assert!(
            matches!(&startup, Startup::OnProbation(m) if m.switched_at == Some(first)),
            "a later start keeps the first one's time: {startup:?}"
        );
    }

    /// A run rolled back at its deadline without a reply leaves the previous version an outcome
    /// that names the Server and the deadline, failed and counted as a rollback. The Supervisors
    /// down do not change that.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn the_outcome_of_a_deadline_rollback_names_the_deadline() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, layout, exe) = switched(&dir.path().join("install"), &state);
        record_probation(&state, &mut marker, false, &["otelcol-0".to_string()]).expect("record");

        let reason = past_deadline(&marker, DEADLINE);
        roll_back(&state, &exe, load_record(&state), &marker, reason).expect("roll back");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
        );

        // The previous version comes up next and reports it.
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = start(&state, &previous, "1.0.0", 0);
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

    /// A rollback records its cause in the probation before `current` moves. A run that stops in
    /// between leaves the previous version the rollback to report, with its cause and the retry it
    /// earns (CLT-self-update-deadline-server-fallback §5, CLT-self-update-retry-in-record §2,
    /// finding 4 of the self-update review).
    /// Verifies: CLT-self-update-deadline-server-fallback, CLT-self-update-retry-in-record, CLT-self-update-state-one-record
    #[cfg(unix)]
    #[test]
    fn a_rollback_cut_short_after_the_pointer_moved_still_reports_its_cause() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = switched(&dir.path().join("install"), &state);
        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();
        block_current(&layout);
        assert!(on_start_as(&state, &exe, "2.0.0", DEADLINE, past).is_err());
        let record = load_record(&state);
        assert_eq!(record.outcome, None, "nothing finished");
        let recorded = record.probation.expect("the probation stays");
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
        let (startup, record) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, past).expect("start");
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
        assert_eq!(load_record(&state).probation, None);
        assert!(
            hand_over(&state, record, DELAY, past).retry.is_some(),
            "the rollback earns its retry"
        );
    }

    /// A rollback cut short before `current` moved is done again by the next start of the new
    /// version, with the recorded cause, though that start is within the deadline and its
    /// attempts (CLT-self-update-deadline-server-fallback §5).
    /// Verifies: CLT-self-update-deadline-server-fallback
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
        let startup = start(&state, &exe, "2.0.0", within);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
        );
        let owed = load_record(&state).outcome.expect("an outcome is owed");
        assert!(owed.rolled_back, "{owed:?}");
        assert!(
            owed.error
                .as_deref()
                .is_some_and(|e| e.contains("within 1800 s")),
            "the recorded cause: {owed:?}"
        );
    }

    /// The end of a probation is one write: the probation goes and the outcome stands, for a
    /// commit, a rollback, and a version that did not take over. A start then reports the
    /// outcome, and runs no second probation (finding 5 of the self-update review).
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn the_end_of_a_probation_leaves_its_outcome_and_no_probation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let ended = |state: &Path| {
            let record = load_record(state);
            assert_eq!(record.probation, None, "{record:?}");
            record.outcome.expect("the outcome stands")
        };

        commit(&state, &marker);
        let outcome = ended(&state);
        assert_eq!(outcome.error, None);
        assert_eq!(
            outcome.switched_at, marker.switched_at,
            "the outcome names the switch"
        );
        let startup = start(&state, &exe, "2.0.0", 1_001);
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.error.is_none()),
            "{startup:?}"
        );

        store_probation(&state, &marker);
        let reason = past_deadline(&marker, DEADLINE);
        roll_back(&state, &exe, load_record(&state), &marker, reason).expect("roll back");
        assert!(ended(&state).rolled_back);
        let startup = start(&state, &previous, "1.0.0", 1_001);
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.rolled_back),
            "{startup:?}"
        );

        store_probation(&state, &marker);
        let startup = start(&state, &previous, "1.0.0", 1_001);
        assert!(matches!(startup, Startup::Outcome(_)), "{startup:?}");
        let outcome = ended(&state);
        assert!(
            !outcome.rolled_back && outcome.error.is_some(),
            "{outcome:?}"
        );
    }

    /// A start reports an outcome the end of a probation left, once: the hand-over drops it, and
    /// the next start is an ordinary one. This holds for the commit and for the rollback, whose
    /// previous version reports the rollback, not a switch that did not take over
    /// (CLT-self-update-commits-via-record §9, CLT-self-update-deadline-server-fallback §5).
    /// Verifies: CLT-self-update-commits-via-record, CLT-self-update-deadline-server-fallback
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_marker_left_beside_its_outcome_is_reported_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);

        // The commit ended the probation, and the run stopped before any start handed it on.
        commit(&state, &marker);
        let (startup, record) = on_start_as(&state, &exe, "2.0.0", DEADLINE, 1_001).expect("start");
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.error.is_none()),
            "{startup:?}"
        );
        let _ = hand_over(&state, record, DELAY, 1_001);
        assert_eq!(
            start(&state, &exe, "2.0.0", 1_002),
            Startup::Ordinary,
            "reported once"
        );

        // The rollback ended the probation, and the run stopped before any start handed it on.
        store_probation(&state, &marker);
        let reason = past_deadline(&marker, DEADLINE);
        roll_back(&state, &exe, load_record(&state), &marker, reason).expect("roll back");
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let (startup, record) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, 1_002).expect("start");
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.rolled_back),
            "{startup:?}"
        );
        let _ = hand_over(&state, record, DELAY, 1_002);
        assert_eq!(
            start(&state, &previous, "1.0.0", 1_003),
            Startup::Ordinary,
            "reported once"
        );
    }

    /// A run on probation that had a reply records it in the marker, with the named Supervisors
    /// still down. A rollback at the deadline then names those Supervisors, in the run and on a
    /// start past the deadline, and so does the audit record.
    /// Verifies: CLT-self-update-deadline-server-fallback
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
        let cause = past_deadline(&marker, DEADLINE);
        roll_back(&state, &exe, load_record(&state), &marker, cause).expect("roll back");
        let owed = load_record(&state).outcome.expect("an outcome is owed");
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

        // On a start past the deadline: the probation on disk carries both facts.
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();
        let mut installer = Installer::new(state.clone(), None, Some(marker), DEADLINE);
        installer.record_probation(true, &names);
        let stored = load_record(&state).probation.expect("the probation stays");
        assert!(stored.replied);
        assert_eq!(stored.unhealthy, names);
        installer.record_probation(false, &names[1..]);
        assert!(
            load_record(&state)
                .probation
                .expect("the probation stays")
                .replied,
            "a recorded reply stays"
        );
        let startup = start(&state, &exe, "2.0.0", past);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let owed = load_record(&state).outcome.expect("an outcome is owed");
        assert!(
            owed.error
                .as_deref()
                .is_some_and(|e| e
                    .contains("its Supervisors otelcol-2 were not healthy again within 1800 s")),
            "{owed:?}"
        );
    }

    /// A run that recorded a reply, and no named Supervisor down, rolls back at its deadline with
    /// an outcome that names the Server and no Supervisor: the run that rolled back had no reply
    /// of its own.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn a_deadline_rollback_after_a_reply_with_no_supervisor_down_names_the_server() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        marker.supervisors = vec!["otelcol-0".to_string()];
        record_probation(&state, &mut marker, true, &[]).expect("record");
        assert!(marker.replied && marker.unhealthy.is_empty());

        let cause = past_deadline(&marker, DEADLINE);
        roll_back(&state, &exe, load_record(&state), &marker, cause).expect("roll back");
        let owed = load_record(&state).outcome.expect("an outcome is owed");
        let error = owed.error.as_deref().unwrap_or_default();
        assert_eq!(
            error, "the new version 2.0.0 did not reach the Server within 1800 s",
            "{owed:?}"
        );
        assert!(owed.rolled_back, "{owed:?}");
    }

    /// The deadline of a version on probation is its switch plus the deadline, in UTC, in RFC
    /// 3339 form, and only a run on probation has one
    /// (CLT-self-update-probation-reports-installing §7).
    /// Verifies: CLT-self-update-probation-reports-installing
    #[test]
    fn the_deadline_of_a_probation_is_its_switch_plus_the_deadline_in_utc() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut marker = marker(dir.path(), 1);
        marker.switched_at = Some(1_764_583_200);
        let installer = Installer::new(dir.path().to_path_buf(), None, Some(marker), DEADLINE);
        assert_eq!(
            installer.probation_deadline().as_deref(),
            Some("2025-12-01T10:30:00Z")
        );
        let ordinary = Installer::new(dir.path().to_path_buf(), None, None, DEADLINE);
        assert_eq!(ordinary.probation_deadline(), None);
    }

    /// A version on probation that was offered itself again, and echoed nothing, still rolls back
    /// at its deadline as before. The previous version reports the package failed and echoes the
    /// aggregate of the offer the version came in
    /// (CLT-self-update-probation-reports-installing §9).
    /// Verifies: CLT-self-update-probation-reports-installing
    #[test]
    fn a_rollback_after_an_offer_on_probation_reports_the_failure_and_its_echo() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, _exe) = switched(&dir.path().join("install"), &state);
        let aggregate = hex::decode(&marker.all_packages_hash_hex).expect("hex");

        // The run on probation: the offer of its own version reaches the updater, which records
        // nothing for it, and the deadline passes.
        let mut installer = Installer::new(state.clone(), None, Some(marker.clone()), DEADLINE);
        installer.offered(&aggregate);
        installer.record_probation(true, &[]);
        let cause = past_deadline(
            &load_record(&state).probation.expect("the probation stands"),
            DEADLINE,
        );
        let exe = marker.new_dir.join(BINARY_FILENAME);
        roll_back(&state, &exe, load_record(&state), &marker, cause).expect("roll back");

        // The previous version comes up next, reports the failure, and echoes the aggregate.
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let (startup, record) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, 0).expect("start");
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
        assert_eq!(outcome.all_packages_hash_hex, marker.all_packages_hash_hex);
        let held = hand_over(&state, record, None, 0);
        assert_eq!(held.echo, Some(aggregate));
    }

    /// The run's timer resolves when what is left of the deadline has run out, not before, and
    /// never after a reply has committed the version. Under a paused clock.
    /// Verifies: CLT-self-update-deadline-server-fallback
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
    /// Verifies: CLT-self-update-retry-in-record
    #[test]
    fn a_rollback_writes_a_retry_and_a_failed_probe_does_not() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        for _ in 0..MAX_ATTEMPTS {
            start(&state, &exe, "2.0.0", 1_000);
        }
        let startup = start(&state, &exe, "2.0.0", 1_000);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let (startup, record) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, 1_000).expect("start");
        assert!(matches!(startup, Startup::Outcome(_)), "{startup:?}");

        let held = hand_over(&state, record, DELAY, 5_000);
        let expected = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 5_000,
            spent: false,
        };
        assert_eq!(held.retry.as_ref(), Some(&expected));
        assert_eq!(
            load_record(&state).retry,
            Some(expected),
            "a start reads it back"
        );
        let (_, record) = on_start_as(&state, &previous, "1.0.0", DEADLINE, 9_000).expect("start");
        assert_eq!(
            hand_over(&state, record, DELAY, 9_000).retry,
            load_record(&state).retry,
            "a later start holds the recorded retry"
        );

        // An update that did not take over is reported failed, not rolled back.
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("state");
        store_probation(&other, &marker);
        let (startup, record) =
            on_start_as(&other, &previous, "1.0.0", DEADLINE, 1_000).expect("start");
        let Startup::Outcome(not_taken) = startup else {
            panic!("an outcome is owed");
        };
        assert!(!not_taken.rolled_back);
        assert_eq!(hand_over(&other, record, DELAY, 5_000).retry, None);
        assert_eq!(load_record(&other).retry, None);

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
        assert_eq!(load_record(&other).retry, None);
    }

    /// A failed self-update records its echo where it records the outcome, so the echo stands
    /// before any process reports the failure: after a rollback, and after an update that did not
    /// take over. A commit records none, and drops one that stands.
    /// Verifies: CLT-self-update-echo-in-record
    #[test]
    fn a_failed_self_update_writes_its_echo_before_it_reports() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        for _ in 0..MAX_ATTEMPTS {
            start(&state, &exe, "2.0.0", 1_000);
            assert_eq!(
                load_record(&state).echoed(),
                None,
                "a version on probation echoes nothing"
            );
        }
        let startup = start(&state, &exe, "2.0.0", 1_000);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let record = load_record(&state);
        assert!(record.outcome.is_some(), "the rollback is not reported yet");
        assert_eq!(record.echoed(), Some(vec![0xef, 0x01]), "the rollback");

        // An update that did not take over, reported by the previous version.
        let other = dir.path().join("other");
        std::fs::create_dir_all(&other).expect("state");
        store_probation(&other, &marker);
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = start(&other, &previous, "1.0.0", 1_000);
        assert!(matches!(startup, Startup::Outcome(_)), "{startup:?}");
        assert_eq!(
            load_record(&other).echoed(),
            Some(vec![0xef, 0x01]),
            "not taken over"
        );

        // A commit writes none, and drops the one that stands.
        commit(&other, &marker);
        let record = load_record(&other);
        assert_eq!(record.echoed(), None, "a commit");
        assert_eq!(record.outcome.and_then(|o| o.error), None);
    }

    /// The write that ends a probation in a failure sets the echo with the outcome. A start after
    /// it, before any report, holds the echo (CLT-self-update-echo-in-record §1).
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_failure_sets_its_echo_in_the_write_that_ends_the_probation() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);

        let reason = past_deadline(&marker, DEADLINE);
        roll_back(&state, &exe, load_record(&state), &marker, reason).expect("roll back");
        let record = load_record(&state);
        assert_eq!(record.probation, None);
        assert_eq!(record.echoed(), Some(vec![0xef, 0x01]));
        assert!(record.outcome.is_some_and(|o| o.error.is_some()));

        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let (_, record) = on_start_as(&state, &previous, "1.0.0", DEADLINE, 1_001).expect("start");
        assert_eq!(
            hand_over(&state, record, DELAY, 1_001).echo,
            Some(vec![0xef, 0x01])
        );
    }

    /// The write that hands on the outcome of a rollback sets the retry the rollback earns. A
    /// start after it holds the retry and reports no outcome again; no window lies between the two.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn the_hand_over_of_a_rollback_sets_its_retry_in_the_same_write() {
        let dir = tempfile::tempdir().expect("tempdir");
        let rollback = UpdateOutcome {
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: "ef01".to_string(),
            error: Some("the new version 2.0.0 did not stay up after 3 attempts".to_string()),
            rolled_back: true,
            retry: false,
            switched_at: Some(1_000),
        };
        store_record(
            dir.path(),
            &SelfUpdateRecord {
                outcome: Some(rollback),
                ..SelfUpdateRecord::default()
            },
        )
        .expect("store");

        let (startup, record) =
            on_start_as(dir.path(), Path::new("/nowhere"), "1.0.0", DEADLINE, 2_000)
                .expect("start");
        assert!(matches!(startup, Startup::Outcome(_)), "{startup:?}");
        let held = hand_over(dir.path(), record, DELAY, 2_000);
        let earned = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 2_000,
            spent: false,
        };
        assert_eq!(held.retry, Some(earned.clone()));
        let record = load_record(dir.path());
        assert_eq!(record.outcome, None);
        assert_eq!(record.retry, Some(earned.clone()));

        let (startup, record) =
            on_start_as(dir.path(), Path::new("/nowhere"), "1.0.0", DEADLINE, 3_000)
                .expect("start");
        assert_eq!(startup, Startup::Ordinary);
        assert_eq!(
            hand_over(dir.path(), record, DELAY, 3_000).retry,
            Some(earned)
        );
    }

    /// Spending the retry marks it spent and drops the echo in one write. A start after it holds
    /// the spent retry and echoes nothing.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn spending_the_retry_drops_the_echo_in_the_same_write() {
        let dir = tempfile::tempdir().expect("tempdir");
        let retry = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 1_000,
            spent: false,
        };
        store_record(
            dir.path(),
            &SelfUpdateRecord {
                retry: Some(retry.clone()),
                echo: Some(UpdateEcho {
                    all_packages_hash_hex: "ef01".to_string(),
                }),
                ..SelfUpdateRecord::default()
            },
        )
        .expect("store");

        assert!(spend_retry(dir.path()));
        let record = load_record(dir.path());
        assert_eq!(record.echo, None);
        assert!(record.retry.as_ref().is_some_and(|retry| retry.spent));

        let (_, record) = on_start_as(dir.path(), Path::new("/nowhere"), "1.0.0", DEADLINE, 2_000)
            .expect("start");
        let held = hand_over(dir.path(), record, DELAY, 2_000);
        assert_eq!(held.echo, None);
        assert!(held.retry.is_some_and(|retry| retry.spent));

        // No retry stands: nothing is spent, and the echo stays recorded.
        let none = tempfile::tempdir().expect("tempdir");
        store_record(
            none.path(),
            &SelfUpdateRecord {
                echo: Some(UpdateEcho {
                    all_packages_hash_hex: "ef01".to_string(),
                }),
                ..SelfUpdateRecord::default()
            },
        )
        .expect("store");
        assert!(!spend_retry(none.path()));
        assert_eq!(load_record(none.path()).echoed(), Some(vec![0xef, 0x01]));
    }

    /// A rollback cut short after its audit entry and before the write that ends the probation
    /// leaves the next start to end it. That start writes no second `self_update.rolled_back` for
    /// the same switch (note 5 of the review of the fixes). A later probation's rollback is
    /// written again.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_rollback_cut_short_after_its_audit_entry_writes_no_second_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (mut marker, layout, _exe) = switched(&dir.path().join("install"), &state);
        let reason = past_deadline(&marker, DEADLINE);
        // What the rollback left: the cause in the probation, `current` back, the audit entry.
        marker.rolling_back = Some(reason.clone());
        store_probation(&state, &marker);
        layout
            .set_current(&marker.previous_dir)
            .expect("point back");
        record_end(
            &state,
            "self_update.rolled_back",
            "rolled_back",
            &marker,
            Some(&reason),
        );
        let rollbacks = |state: &Path| {
            crate::audit::entries(state)
                .iter()
                .filter(|entry| entry["event"] == "self_update.rolled_back")
                .count()
        };
        assert_eq!(rollbacks(&state), 1);

        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let startup = start(&state, &previous, "1.0.0", 1_001);
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.rolled_back),
            "{startup:?}"
        );
        assert_eq!(rollbacks(&state), 1, "the rollback is on the record once");

        // Another probation, switched at another time, rolls back: its entry is written.
        marker.switched_at = Some(5_000);
        store_probation(&state, &marker);
        start(&state, &previous, "1.0.0", 5_001);
        assert_eq!(rollbacks(&state), 2);
    }

    /// The retried offer rolling back again is final: the spent retry stays as it was, and no new
    /// one is written for that aggregate. A rollback of another offer earns its own.
    /// Verifies: CLT-self-update-retry-in-record
    #[test]
    fn a_second_rollback_of_the_same_offer_writes_no_retry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let spent = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 1_000,
            spent: true,
        };
        let mut rollback = UpdateOutcome {
            version: "2.0.0".to_string(),
            package_hash_hex: "abcd".to_string(),
            all_packages_hash_hex: "ef01".to_string(),
            error: Some("the new version 2.0.0 did not reach the Server within 1800 s".to_string()),
            rolled_back: true,
            retry: false,
            switched_at: Some(1_000),
        };
        let reported = |rollback: &UpdateOutcome| SelfUpdateRecord {
            outcome: Some(rollback.clone()),
            retry: Some(spent.clone()),
            ..SelfUpdateRecord::default()
        };

        let held = hand_over(dir.path(), reported(&rollback), DELAY, 30_000);
        assert_eq!(held.retry.as_ref(), Some(&spent), "no new retry");
        assert_eq!(load_record(dir.path()).retry, Some(spent.clone()));

        rollback.all_packages_hash_hex = "ef02".to_string();
        let held = hand_over(dir.path(), reported(&rollback), DELAY, 30_000);
        assert_eq!(
            held.retry,
            Some(UpdateRetry {
                all_packages_hash_hex: "ef02".to_string(),
                rolled_back_at: 30_000,
                spent: false,
            })
        );
    }

    /// The switch to the offer a spent retry names marks its probation as the retry. An unspent
    /// retry, a spent one of another offer, and no retry mark nothing, and an unmarked marker
    /// writes no mark.
    /// Verifies: CLT-self-update-retry-in-record
    #[test]
    fn an_install_of_a_spent_retrys_offer_marks_the_marker_as_the_retry() {
        let root = tempfile::tempdir().expect("tempdir");
        let state = root.path().join("state");
        let (laid, layout, _) = laid_out(root.path(), &state);
        let held = layout.hold().expect("hold");
        let switched_with = |retry: Option<&UpdateRetry>| {
            store_record(
                &state,
                &SelfUpdateRecord {
                    retry: retry.cloned(),
                    ..SelfUpdateRecord::default()
                },
            )
            .expect("store");
            let marker = UpdateMarker::at_switch(
                laid.previous_dir.clone(),
                laid.new_dir.clone(),
                "2.0.0",
                b"\xab",
                b"\xef\x01",
                &[],
            );
            switch(&state, &held, marker).expect("switch");
            load_record(&state).probation.expect("the probation")
        };
        assert!(!switched_with(None).retry, "no retry recorded");
        let mut retry = UpdateRetry {
            all_packages_hash_hex: "ef01".to_string(),
            rolled_back_at: 1_000,
            spent: false,
        };
        assert!(!switched_with(Some(&retry)).retry, "the retry is not spent");
        retry.all_packages_hash_hex = "ef02".to_string();
        retry.spent = true;
        let unmarked = switched_with(Some(&retry));
        assert!(!unmarked.retry, "the spent retry names another offer");
        let unmarked = serde_json::to_value(unmarked).expect("serialize");
        assert!(unmarked.get("retry").is_none(), "{unmarked}");

        retry.all_packages_hash_hex = "ef01".to_string();
        assert!(switched_with(Some(&retry)).retry);
    }

    /// The retry rolls back after an offer of another aggregate dropped the retry from the record
    /// during its probation. The rollback is final: the previous version records no retry, and
    /// the echo of the offer stands.
    /// Verifies: CLT-self-update-retry-in-record
    #[cfg(unix)]
    #[test]
    fn a_rollback_of_the_retry_is_final_though_its_retry_file_is_gone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (laid, layout, exe) = laid_out(&dir.path().join("install"), &state);
        let spent = UpdateRetry {
            all_packages_hash_hex: laid.all_packages_hash_hex.clone(),
            rolled_back_at: 1_000,
            spent: true,
        };
        store_record(
            &state,
            &SelfUpdateRecord {
                retry: Some(spent),
                ..SelfUpdateRecord::default()
            },
        )
        .expect("store");
        let marker = UpdateMarker::at_switch(
            laid.previous_dir,
            laid.new_dir,
            "2.0.0",
            b"\xab\xcd",
            b"\xef\x01",
            &[],
        );
        switch(&state, &layout.hold().expect("hold"), marker).expect("switch");
        let marker = load_record(&state).probation.expect("the probation");
        assert!(marker.retry);
        // The offer of another aggregate, held for the probation, ends the retry.
        let mut installer = Installer::new(state.clone(), None, Some(marker.clone()), DEADLINE);
        installer.offered(b"another");
        assert_eq!(load_record(&state).retry, None);

        let past = marker.switched_at.expect("the switch time") + DEADLINE.as_secs();
        let startup = start(&state, &exe, "2.0.0", past);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let (startup, record) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, past).expect("start");
        let Startup::Outcome(rollback) = startup else {
            panic!("the previous version owes the outcome");
        };
        assert!(rollback.rolled_back && rollback.retry, "{rollback:?}");

        let held = hand_over(&state, record, DELAY, past);
        assert_eq!(held.retry, None);
        assert_eq!(load_record(&state).retry, None, "no retry is recorded");
        assert_eq!(held.echo, Some(vec![0xef, 0x01]), "the echo stands");
    }

    /// A marker an older version wrote has no mark, and reads as not a retry: its rollback earns
    /// the one retry when no retry in the record names its offer.
    /// Verifies: CLT-self-update-retry-in-record
    #[cfg(unix)]
    #[test]
    fn a_marker_without_the_mark_reads_as_not_a_retry() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, _) = laid_out(&dir.path().join("install"), &state);
        // The rollback an older version decided, and the pointer it moved back.
        let older = serde_json::json!({
            "probation": {
                "previous_dir": marker.previous_dir,
                "new_dir": marker.new_dir,
                "version": "2.0.0",
                "package_hash_hex": "abcd",
                "all_packages_hash_hex": "ef01",
                "attempts": 4,
                "switched_at": 1_000,
                "rolling_back": "the new version 2.0.0 did not stay up after 3 attempts",
            }
        });
        std::fs::write(record_path(&state), older.to_string()).expect("write");
        layout
            .set_current(&marker.previous_dir)
            .expect("point back");
        assert!(
            !load_record(&state)
                .probation
                .expect("the older probation loads")
                .retry
        );

        let previous = marker.previous_dir.join(BINARY_FILENAME);
        let (startup, record) =
            on_start_as(&state, &previous, "1.0.0", DEADLINE, 2_000).expect("start");
        let Startup::Outcome(rollback) = startup else {
            panic!("the previous version owes the outcome");
        };
        assert!(rollback.rolled_back && !rollback.retry, "{rollback:?}");
        assert_eq!(
            hand_over(&state, record, DELAY, 2_000).retry,
            Some(UpdateRetry {
                all_packages_hash_hex: "ef01".to_string(),
                rolled_back_at: 2_000,
                spent: false,
            }),
            "the rollback earns the one retry"
        );
    }

    /// A start that finds the marker 0.8.8 left reads it as the probation, with a switch time,
    /// and removes it once the record holds it. The probation keeps that it came from 0.8.8. The
    /// next start reads the record alone. The other files of 0.8.8 stay unread.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_start_reads_the_marker_of_0_8_8_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = laid_out(&dir.path().join("install"), &state);
        std::fs::write(
            state.join(MARKER_OF_0_8_8),
            marker_as_0_8_8_writes(&marker).to_string(),
        )
        .expect("the marker of 0.8.8");
        let unread = serde_json::json!({
            "version": "1.0.0",
            "package_hash_hex": "ffff",
            "error": null,
        });
        std::fs::write(state.join(OUTCOME_OF_0_8_8), unread.to_string()).expect("an old outcome");

        let startup = start(&state, &exe, "2.0.0", 7_000);
        let Startup::OnProbation(probation) = startup else {
            panic!("expected a probation, got {startup:?}");
        };
        assert!(probation.from_0_8_8);
        assert_eq!(probation.switched_at, Some(7_000));
        assert_eq!(probation.attempts, 1);
        assert!(!state.join(MARKER_OF_0_8_8).exists(), "read once");
        assert_eq!(load_record(&state).probation, Some(*probation));

        let startup = start(&state, &exe, "2.0.0", 7_060);
        assert!(
            matches!(&startup, Startup::OnProbation(m)
                if m.attempts == 2 && m.switched_at == Some(7_000) && m.from_0_8_8),
            "{startup:?}"
        );
        assert!(
            state.join(OUTCOME_OF_0_8_8).exists(),
            "not read, and not removed"
        );
    }

    /// A start that finds the marker of 0.8.8 beside a record reads the marker as the probation,
    /// whatever the record holds: a crash between the write of the record and the removal of the
    /// marker reads the same probation again.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_marker_of_0_8_8_beside_a_record_is_read_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = laid_out(&dir.path().join("install"), &state);
        let mut migrated = marker.clone();
        migrated.from_0_8_8 = true;
        migrated.switched_at = Some(7_000);
        store_record(
            &state,
            &SelfUpdateRecord {
                probation: Some(migrated),
                retry: Some(UpdateRetry {
                    all_packages_hash_hex: "aaaa".to_string(),
                    rolled_back_at: 1,
                    spent: true,
                }),
                ..SelfUpdateRecord::default()
            },
        )
        .expect("store");
        std::fs::write(
            state.join(MARKER_OF_0_8_8),
            marker_as_0_8_8_writes(&marker).to_string(),
        )
        .expect("the marker of 0.8.8");

        let startup = start(&state, &exe, "2.0.0", 7_005);
        assert!(
            matches!(&startup, Startup::OnProbation(m)
                if m.attempts == 1 && m.from_0_8_8 && m.version == marker.version
                    && m.switched_at == Some(7_000)),
            "the same probation, switched when the first start read it: {startup:?}"
        );
        assert!(!state.join(MARKER_OF_0_8_8).exists());
        assert!(
            load_record(&state).retry.is_some(),
            "the rest of the record stays"
        );
    }

    /// A rollback of a probation that came from the marker of 0.8.8 leaves `update-outcome.json`
    /// as 0.8.8 reads it before `current` moves back, and removes the record once it has moved.
    /// 0.8.8 then reports the rollback and echoes the offer, and is not offered the version again.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_rollback_of_a_probation_from_0_8_8_leaves_the_outcome_0_8_8_reads() {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)] // read for its shape alone
        struct OutcomeOf088 {
            version: String,
            package_hash_hex: String,
            #[serde(default)]
            all_packages_hash_hex: String,
            error: Option<String>,
            #[serde(default)]
            rolled_back: bool,
        }

        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, layout, exe) = laid_out(&dir.path().join("install"), &state);
        std::fs::write(
            state.join(MARKER_OF_0_8_8),
            marker_as_0_8_8_writes(&marker).to_string(),
        )
        .expect("the marker of 0.8.8");
        start(&state, &exe, "2.0.0", 7_000);
        let past = 7_000 + DEADLINE.as_secs();

        // The outcome of 0.8.8 is written before `current` moves: a rollback whose pointer cannot
        // move has written it already, with the cause in the record's probation.
        #[cfg(unix)]
        {
            block_current(&layout);
            assert!(on_start_as(&state, &exe, "2.0.0", DEADLINE, past).is_err());
            assert!(
                state.join(OUTCOME_OF_0_8_8).exists(),
                "written before the pointer moves"
            );
            let probation = load_record(&state).probation.expect("the probation stays");
            assert!(probation.rolling_back.is_some(), "{probation:?}");
            unblock_current(&layout, &marker.new_dir);
            std::fs::remove_file(state.join(OUTCOME_OF_0_8_8)).expect("the outcome of 0.8.8");
        }

        let startup = start(&state, &exe, "2.0.0", past);
        assert!(matches!(startup, Startup::RolledBack(_)), "{startup:?}");
        assert_eq!(
            std::fs::canonicalize(layout.current()).expect("current resolves"),
            std::fs::canonicalize(&marker.previous_dir).expect("previous resolves"),
        );
        assert!(
            !record_path(&state).exists(),
            "0.8.8 reads none of the record"
        );
        let written = std::fs::read(state.join(OUTCOME_OF_0_8_8)).expect("the outcome of 0.8.8");
        let outcome: OutcomeOf088 =
            serde_json::from_slice(&written).expect("as 0.8.8 reads it, field for field");
        assert_eq!(outcome.version, "2.0.0");
        assert_eq!(outcome.package_hash_hex, "abcd");
        assert_eq!(outcome.all_packages_hash_hex, "ef01");
        assert!(outcome.rolled_back);
        assert!(
            outcome
                .error
                .as_deref()
                .is_some_and(|e| e.contains("did not reach the Server within 1800 s")),
            "the cause"
        );
    }

    /// A commit whose write fails keeps its effect: the run writes the end of the probation again
    /// at the next call of the port, here an install. That install then finds no probation, and a
    /// later start finds the outcome, not a probation it could roll back.
    /// Verifies: CLT-self-update-state-one-record
    #[cfg(unix)]
    #[test]
    fn a_commit_whose_write_fails_is_written_again_by_the_run() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, exe) = switched(&dir.path().join("install"), &state);
        let temporary = state.join(format!("{RECORD_FILE}~"));
        std::fs::create_dir(&temporary).expect("a blocker");
        std::fs::write(temporary.join("content"), b"").expect("content");

        let mut installer = Installer::new(state.clone(), None, Some(marker.clone()), DEADLINE);
        installer.commit_probation();
        assert!(load_record(&state).probation.is_some(), "the write failed");

        std::fs::remove_dir_all(&temporary).expect("the blocker");
        let artifact = dir.path().join("artifact");
        std::fs::write(&artifact, b"client").expect("artifact");
        let refused = installer.install(&artifact, "0.0.1", b"h", b"agg", &[]);
        assert!(refused.is_err_and(|e| e.contains("downgrade")));
        let record = load_record(&state);
        assert_eq!(record.probation, None);
        assert!(record.outcome.is_some_and(|o| o.error.is_none()));
        let startup = start(&state, &exe, "2.0.0", 1_000 + DEADLINE.as_secs());
        assert!(
            matches!(&startup, Startup::Outcome(o) if o.error.is_none()),
            "{startup:?}"
        );
    }

    /// A commit cut short after its audit entry and before its write commits again at the next
    /// start, and writes no second `self_update.committed` for the same switch.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_commit_cut_short_after_its_audit_entry_writes_no_second_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = dir.path().join("state");
        let (marker, _layout, _exe) = switched(&dir.path().join("install"), &state);
        record_end(&state, "self_update.committed", "committed", &marker, None);

        assert!(commit(&state, &marker));
        let commits = crate::audit::entries(&state)
            .iter()
            .filter(|entry| entry["event"] == "self_update.committed")
            .count();
        assert_eq!(commits, 1);
    }

    /// A record that is there but cannot be read may hold a probation: the start decides nothing,
    /// fails, and writes nothing over it, and so does a step of the run.
    /// Verifies: CLT-self-update-state-one-record
    #[test]
    fn a_record_that_cannot_be_read_is_not_written_over() {
        let dir = tempfile::tempdir().expect("tempdir");
        // No regular file: the read fails with something other than "not found".
        std::fs::create_dir(record_path(dir.path())).expect("a record that cannot be read");
        std::fs::write(record_path(dir.path()).join("content"), b"").expect("content");

        assert!(on_start_as(dir.path(), Path::new("/nowhere"), "1.0.0", DEADLINE, 1_000).is_err());
        let mut installer = Installer::new(dir.path().to_path_buf(), None, None, DEADLINE);
        installer.record_echo(b"agg");
        assert!(!spend_retry(dir.path()));
        assert!(
            record_path(dir.path()).join("content").exists(),
            "nothing written over it"
        );
    }

    /// A binary that cannot run at all is the failure class no post-restart mechanism can catch,
    /// because it never gets far enough to count an attempt. Refusing it is the whole reason the
    /// probe happens before the pointer moves.
    /// Verifies: CLT-self-update-commits-via-record
    #[test]
    fn the_probe_refuses_a_binary_that_cannot_run() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("not-there");
        assert!(probe(&missing, "2.0.0").is_err());
    }

    /// A program that runs happily and answers something else: offered under the configured
    /// package name, and still not this Client. Unix-only because the impostor is a shell script;
    /// what it proves is platform-independent.
    /// Verifies: CLT-self-update-commits-via-record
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

    /// Verifies: CLT-self-update-commits-via-record, OPS-cargo-decides-product-version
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
    /// Verifies: OPS-cargo-decides-product-version, CLT-self-update-commits-via-record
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
    /// Verifies: CLT-self-update-commits-via-record, OPS-cargo-decides-product-version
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
    /// Verifies: CLT-self-update-commits-via-record, PKG-versions-high-water-mark-floor
    /// Verifies: OPS-cargo-decides-product-version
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
