//! The Client updating itself (CLT-self-update-commits-via-record): the decisions, apart from the host that carries them out.
//!
//! The Client's own Agent accepts a package like any Supervisor's, but nothing outlives the
//! process that installs it. So the install is split across a restart. Before it, the
//! [`SelfUpdater`] stages, proves and points at the new version. After it, the next process either
//! commits that version or rolls back. This module holds the port and the state the Engine keeps
//! about it: whether self-update is armed, whether the Server has answered this process, whether
//! the deadline of a version on probation has passed, whether a rolled-back offer is due its one
//! retry, and whether the run has to end. The adapter on the CLT-accounts-network-and-sysusers version directories is
//! [`installer`].

pub mod installer;

use std::path::Path;
use std::sync::{Arc, Mutex};

/// What `client self-check` prints. A package can be offered under the configured name and still
/// be some other program; this is what only this program answers.
pub const SELF_CHECK_TOKEN: &str = "supervisor self-check ok version=";

/// The exit code that asks the service manager for a restart (CLT-self-update-commits-via-record). Non-zero on purpose:
/// "restart on failure" is what all three managers offer, and there is no "restart on success".
pub const EXIT_RESTART_FOR_UPDATE: i32 = 10;

/// What installs a new version of this Client and closes out one that is on probation.
/// [`SelfUpdate`] decides when; the adapter stages, proves and points at the version directory.
pub trait SelfUpdater: Send {
    /// Installs the verified artifact `staged` as `version`, the package `hash` of the offer whose
    /// aggregate is `all_packages_hash`. The marker names `healthy`, the Supervisors whose Agent
    /// reported healthy at the switch (CLT-self-update-commits-via-record §7). The staged
    /// file has served its purpose whatever the outcome, and is gone afterwards.
    ///
    /// # Errors
    /// Returns an error — with the previous version still current and still running — when the
    /// artifact cannot be installed.
    fn install(
        &self,
        staged: &Path,
        version: &str,
        hash: &[u8],
        all_packages_hash: &[u8],
        healthy: &[String],
    ) -> Result<SelfInstall, String>;

    /// The Supervisors that must report healthy again before this process commits, as the marker
    /// of a version on probation names them (CLT-self-update-commits-via-record §9). None
    /// otherwise, and none in a marker an older Client wrote.
    fn named_supervisors(&self) -> &[String];

    /// The deadline of this process as a version on probation, in UTC, in RFC 3339 form
    /// (CLT-self-update-probation-reports-installing §7). `None` when it is no version on
    /// probation. The adapter dates it from the switch; the core holds no calendar.
    fn probation_deadline(&self) -> Option<String>;

    /// Commits this process as the new version if it is one on probation; nothing otherwise, and
    /// nothing a second time.
    fn commit_probation(&mut self);

    /// Records in the marker of a version on probation that the Server has replied, once
    /// `replied` says so, and the named Supervisors `unhealthy` that are not healthy again
    /// (CLT-self-update-deadline-server-fallback §5). Nothing otherwise.
    fn record_probation(&mut self, replied: bool, unhealthy: &[String]);

    /// Rolls this process back if it is a version on probation whose deadline passed before a
    /// reply committed it: `current` points at the previous version, and the outcome it reports
    /// names the cause the marker records (CLT-self-update-deadline-server-fallback §4, §5).
    /// Nothing otherwise.
    fn roll_back_probation(&mut self);

    /// Deletes a verified artifact the Engine will not install: a self-update held when the run
    /// ends, or a Supervisor's package that arrived after a self-update was staged
    /// (CLT-self-update-waits-for-installs §4, §5).
    fn discard(&self, staged: &Path);

    /// Marks the recorded retry of a rolled-back offer spent and drops the recorded echo, in one
    /// write, and says whether it is recorded so now (CLT-self-update-retry-in-record §4,
    /// CLT-self-update-state-one-record §4). The echo is withdrawn only then: a retry that is not
    /// recorded spent would be withdrawn again after a restart.
    fn spend_retry(&mut self) -> bool;

    /// An offer whose aggregate is `aggregate` reached the Client Agent. Drops the recorded retry
    /// and the recorded echo that name another aggregate, in one write
    /// (CLT-self-update-retry-in-record §6, CLT-self-update-echo-in-record §3).
    fn offered(&mut self, aggregate: &[u8]);

    /// Records that the Client Agent echoes `aggregate`, the aggregate of a self-update that
    /// failed, so every start echoes it (CLT-self-update-echo-in-record §1).
    fn record_echo(&mut self, aggregate: &[u8]);
}

/// What installing a new version of this Client came to.
#[derive(Debug, PartialEq, Eq)]
pub enum SelfInstall {
    /// Staged, proved and pointed at: the run ends, and the version that starts next reports.
    Staged,
    /// The offered version is the one running. There is nothing to do, and saying so is not a
    /// failure: the Baseline says an Agent that already has the offered version "does not need to
    /// do anything".
    AlreadyRunning,
}

/// The self-update state of one run: the armed [`SelfUpdater`], if `[packages] self_update` consents,
/// and the facts that decide what it does next.
#[derive(Default)]
pub struct SelfUpdate {
    updater: Option<Box<dyn SelfUpdater>>,
    /// Set once the Server has answered at all. Reaching the Server is the first fact a new
    /// version needs to commit (CLT-self-update-commits-via-record §9).
    server_answered: bool,
    /// Set once this run has committed, has found its probation settled by the deadline, or has
    /// started to stop: no later fact commits or records anything.
    settled: bool,
    /// Set once an install has moved the `current` pointer: the run must end for the service
    /// manager to start the new version.
    restart: bool,
    /// Where the deadline of a version on probation stands, shared with its [`ProbationWatch`].
    probation: Option<Arc<Mutex<Probation>>>,
    /// The retry recorded for a rolled-back offer (CLT-self-update-retry-in-record).
    retry: Option<Retry>,
    /// The aggregate of a failed self-update the Client Agent echoes, as recorded
    /// (CLT-self-update-echo-in-record).
    echo: Option<Vec<u8>>,
}

/// The retry of a rolled-back offer as the run holds it (CLT-self-update-retry-in-record §3,
/// §4).
struct Retry {
    /// The aggregate of the offer that rolled back.
    aggregate: Vec<u8>,
    /// Resolves when the delay has passed; `None` once the retry is spent or its watch is gone.
    due: Option<tokio::sync::oneshot::Receiver<()>>,
}

/// The delay of a retry, as the run's timer reports it (CLT-self-update-retry-in-record §4).
/// [`SelfUpdate::hold_retry`] hands it out; the clock that decides when the delay has passed is the
/// adapter's ([`installer::watch_retry`]).
pub struct RetryWatch {
    due: tokio::sync::oneshot::Sender<()>,
}

impl RetryWatch {
    /// The delay has passed.
    pub fn due(self) {
        let _ = self.due.send(());
    }
}

/// Where a version on probation stands against its deadline
/// (CLT-self-update-deadline-server-fallback §4). A reply and the deadline race for the one move
/// out of `Watching`; the loser does nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Probation {
    Watching,
    Committed,
    Passed,
    RolledBack,
}

/// Moves `probation` out of `Watching` to `to`, and says whether this call made the move.
fn settle(probation: &Mutex<Probation>, to: Probation) -> bool {
    let mut phase = probation
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if *phase != Probation::Watching {
        return false;
    }
    *phase = to;
    true
}

/// The deadline of a version on probation, as the run's timer reports it
/// (CLT-self-update-deadline-server-fallback §4). [`SelfUpdate::watch_probation`] hands it out; the
/// clock that decides when the deadline is reached is the adapter's
/// ([`installer::watch_deadline`]).
pub struct ProbationWatch {
    probation: Arc<Mutex<Probation>>,
}

impl ProbationWatch {
    /// The deadline is reached. Returns whether it passed before a reply committed the version;
    /// false means a reply came first and the watch has ended.
    #[must_use]
    pub fn pass(&self) -> bool {
        settle(&self.probation, Probation::Passed)
    }
}

impl SelfUpdate {
    /// Arms self-update with what installs a new version and commits this one if it is itself
    /// freshly installed.
    pub fn arm(&mut self, updater: impl SelfUpdater + 'static) {
        self.updater = Some(Box::new(updater));
    }

    /// The Server answered this process: the first of the two facts a version on probation needs
    /// to commit (CLT-self-update-commits-via-record §9). `unhealthy` decides the second:
    /// the Supervisors the marker names, and the set still holds, that do not report healthy.
    /// Without a commit, the marker records the reply and `unhealthy`
    /// (CLT-self-update-deadline-server-fallback §5).
    pub fn server_answered(&mut self, unhealthy: &[String]) {
        self.server_answered = true;
        self.commit_once(unhealthy.is_empty());
        self.record(unhealthy);
    }

    /// A named Supervisor's health changed, or the set changed: `unhealthy` names the
    /// Supervisors the marker names, and the set still holds, that do not report healthy now.
    /// Commits once the Server has answered too (CLT-self-update-commits-via-record §9).
    /// Without a commit, the marker records `unhealthy` (CLT-self-update-deadline-server-fallback
    /// §5).
    pub fn supervisors_changed(&mut self, unhealthy: &[String]) {
        if self.server_answered {
            self.commit_once(unhealthy.is_empty());
        }
        self.record(unhealthy);
    }

    /// The run's shutdown starts: no later fact commits this version or records anything into its
    /// marker. A Supervisor the shutdown stops is not one that left the set, and a reply to a
    /// goodbye is not the Server speaking to a version that keeps running
    /// (CLT-self-update-commits-via-record §9, CLT-self-update-deadline-server-fallback §5).
    pub fn stop(&mut self) {
        self.settled = true;
    }

    /// Hands the updater what the marker of a version on probation records: whether the Server
    /// has answered, and the named Supervisors `unhealthy`
    /// (CLT-self-update-deadline-server-fallback §5). Nothing once the probation is settled: what
    /// the run stops after the deadline is not why it rolled back.
    fn record(&mut self, unhealthy: &[String]) {
        let watching = self.probation.as_ref().is_none_or(|probation| {
            *probation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                == Probation::Watching
        });
        if self.settled || !watching {
            return;
        }
        if let Some(updater) = &mut self.updater {
            updater.record_probation(self.server_answered, unhealthy);
        }
    }

    /// The Supervisors the marker of this version on probation names; none when unarmed or not on
    /// probation (CLT-self-update-commits-via-record §9).
    #[must_use]
    pub fn named_supervisors(&self) -> &[String] {
        self.updater
            .as_ref()
            .map_or(&[], |updater| updater.named_supervisors())
    }

    /// Commits a version on probation once both facts hold, and only once. Committing on facts
    /// rather than on a timer makes the bar "it reached the Server, and what ran before runs
    /// again", not "it survived a clock".
    fn commit_once(&mut self, supervisors_back: bool) {
        if self.settled || !supervisors_back {
            return;
        }
        self.settled = true;
        // A deadline that passed first has the version rolled back; a commit after it commits
        // nothing (CLT-self-update-deadline-server-fallback §4).
        if self
            .probation
            .as_ref()
            .is_some_and(|probation| !settle(probation, Probation::Committed))
        {
            return;
        }
        if let Some(updater) = &mut self.updater {
            updater.commit_probation();
        }
    }

    /// Holds the retry recorded for the rolled-back offer whose aggregate is `aggregate`
    /// (CLT-self-update-retry-in-record §3). An unspent retry returns the watch on its delay.
    /// Nothing while unarmed: only the self-update records a retry.
    pub fn hold_retry(&mut self, aggregate: Vec<u8>, spent: bool) -> Option<RetryWatch> {
        self.updater.as_ref()?;
        let (watch, due) = if spent {
            (None, None)
        } else {
            let (tx, rx) = tokio::sync::oneshot::channel();
            (Some(RetryWatch { due: tx }), Some(rx))
        };
        self.retry = Some(Retry { aggregate, due });
        watch
    }

    /// Resolves once when the delay of an unspent retry has passed; never otherwise
    /// (CLT-self-update-retry-in-record §4). Safe to drop and call again.
    pub async fn retry_due(&mut self) {
        let Some(due) = self.retry.as_mut().and_then(|retry| retry.due.as_mut()) else {
            return std::future::pending().await;
        };
        let passed = due.await.is_ok();
        if let Some(retry) = self.retry.as_mut() {
            retry.due = None;
        }
        if !passed {
            std::future::pending::<()>().await;
        }
    }

    /// Spends the retry whose delay has passed, and returns the aggregate whose echo the Client
    /// Agent withdraws (CLT-self-update-retry-in-record §4).
    ///
    /// - One write records the retry spent and drops the recorded echo
    ///   (CLT-self-update-echo-in-record §4).
    /// - When that write fails, nothing is returned, and the Client Agent goes on echoing for the
    ///   rest of the run. The record keeps the retry unspent and the echo, so the next start holds
    ///   the retry and echoes the aggregate again.
    pub fn spend_retry(&mut self) -> Option<Vec<u8>> {
        let retry = self.retry.as_ref()?;
        let updater = self.updater.as_mut()?;
        self.echo = None;
        updater.spend_retry().then(|| retry.aggregate.clone())
    }

    /// Holds the echo recorded for a failed self-update whose aggregate is `aggregate`
    /// (CLT-self-update-echo-in-record §2). Returns whether it is held: nothing while
    /// unarmed, since only the self-update records an echo.
    pub fn hold_echo(&mut self, aggregate: Vec<u8>) -> bool {
        if self.updater.is_none() || aggregate.is_empty() {
            return false;
        }
        self.echo = Some(aggregate);
        true
    }

    /// The Client Agent reports a terminal failure of the self-update offered under `aggregate`,
    /// or a refusal of that offer. The echo is recorded before the report
    /// (CLT-self-update-echo-in-record §1); once only, while it stands.
    pub fn failed(&mut self, aggregate: &[u8]) {
        let Some(updater) = self.updater.as_mut() else {
            return;
        };
        if aggregate.is_empty() || self.echo.as_deref() == Some(aggregate) {
            return;
        }
        updater.record_echo(aggregate);
        self.echo = Some(aggregate.to_vec());
    }

    /// An offer whose aggregate is `aggregate` reached the Client Agent. One of another aggregate
    /// than the recorded echo's drops the echo (CLT-self-update-echo-in-record §3), and
    /// one of another aggregate than the retry's ends the retry (CLT-self-update-retry-in-record
    /// §6). One write drops both (CLT-self-update-state-one-record §4).
    pub fn offered(&mut self, aggregate: &[u8]) {
        let ends_echo = self
            .echo
            .as_ref()
            .is_some_and(|echo| echo.as_slice() != aggregate);
        let ends_retry = self
            .retry
            .as_ref()
            .is_some_and(|retry| retry.aggregate != aggregate);
        if ends_echo {
            self.echo = None;
        }
        if ends_retry {
            self.retry = None;
        }
        if ends_echo || ends_retry {
            if let Some(updater) = &mut self.updater {
                updater.offered(aggregate);
            }
        }
    }

    /// Starts the watch on the deadline of a version on probation
    /// (CLT-self-update-deadline-server-fallback §4). A commit and the returned watch race to
    /// settle it. When the watch passes first,
    /// [`roll_back_past_deadline`](Self::roll_back_past_deadline) rolls back.
    pub fn watch_probation(&mut self) -> ProbationWatch {
        let probation = Arc::new(Mutex::new(Probation::Watching));
        self.probation = Some(Arc::clone(&probation));
        ProbationWatch { probation }
    }

    /// The deadline of the version on probation, in UTC, in RFC 3339 form, while the watch on it
    /// runs (CLT-self-update-probation-reports-installing §7). `None` in an ordinary run, while
    /// unarmed, and once the version has committed.
    #[must_use]
    pub fn probation_deadline(&self) -> Option<String> {
        if !self.on_probation() {
            return None;
        }
        self.updater.as_ref()?.probation_deadline()
    }

    /// Whether this run is on probation and holds a verified self-update for it
    /// (CLT-self-update-probation-reports-installing §1, §4). True from the start of the watch on
    /// its deadline until the version commits. A deadline that passed first stays true: the
    /// rollback ends the run, and a held self-update installs nothing. False in an ordinary run.
    #[must_use]
    pub fn on_probation(&self) -> bool {
        self.probation.as_ref().is_some_and(|probation| {
            *probation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                != Probation::Committed
        })
    }

    /// Rolls the version on probation back once its watch has passed the deadline, and turns
    /// [`restart_requested`](Self::restart_requested) true. Returns whether it did: false while
    /// the deadline has not passed, or after the version committed.
    pub fn roll_back_past_deadline(&mut self) -> bool {
        let passed = self.probation.as_ref().is_some_and(|probation| {
            let mut phase = probation
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let passed = *phase == Probation::Passed;
            if passed {
                *phase = Probation::RolledBack;
            }
            passed
        });
        if !passed {
            return false;
        }
        if let Some(updater) = &mut self.updater {
            updater.roll_back_probation();
        }
        self.restart = true;
        true
    }

    /// Installs a verified artifact as a new version of this Client. On success the run has to end,
    /// so [`restart_requested`](Self::restart_requested) turns true.
    ///
    /// # Errors
    /// Returns why the install failed, with the previous version still current and still running.
    pub fn install(
        &mut self,
        staged: &Path,
        version: &str,
        hash: &[u8],
        all_packages_hash: &[u8],
        healthy: &[String],
    ) -> Result<SelfInstall, String> {
        // Unreachable while the capability is only declared with the consent of `[packages] self_update`, but a refusal
        // that says so beats an install that should not have been offered.
        let updater = self
            .updater
            .as_ref()
            .ok_or_else(|| "self-update is not enabled".to_string())?;
        let installed = updater.install(staged, version, hash, all_packages_hash, healthy)?;
        if installed == SelfInstall::Staged {
            self.restart = true;
        }
        Ok(installed)
    }

    /// Deletes a verified artifact the Engine will not install, through the armed updater
    /// (CLT-self-update-waits-for-installs §4, §5). Unarmed, there is none: neither a held nor a
    /// staged self-update exists without one.
    pub fn discard(&self, staged: &Path) {
        if let Some(updater) = &self.updater {
            updater.discard(staged);
        }
    }

    /// Whether an install has moved the `current` pointer and the run must therefore end, so the
    /// service manager restarts into the new version.
    #[must_use]
    pub fn restart_requested(&self) -> bool {
        self.restart
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    struct Fake {
        outcome: fn() -> Result<SelfInstall, String>,
        commits: Arc<AtomicUsize>,
        rollbacks: Arc<AtomicUsize>,
        records: Records,
    }

    impl SelfUpdater for Fake {
        fn install(
            &self,
            _: &Path,
            _: &str,
            _: &[u8],
            _: &[u8],
            _: &[String],
        ) -> Result<SelfInstall, String> {
            (self.outcome)()
        }
        fn named_supervisors(&self) -> &[String] {
            &[]
        }
        fn probation_deadline(&self) -> Option<String> {
            None
        }
        fn commit_probation(&mut self) {
            self.commits.fetch_add(1, Ordering::SeqCst);
        }
        fn record_probation(&mut self, replied: bool, unhealthy: &[String]) {
            self.records
                .lock()
                .expect("records")
                .push((replied, unhealthy.to_vec()));
        }
        fn roll_back_probation(&mut self) {
            self.rollbacks.fetch_add(1, Ordering::SeqCst);
        }
        fn discard(&self, _: &Path) {}
        fn spend_retry(&mut self) -> bool {
            true
        }
        fn offered(&mut self, _: &[u8]) {}
        fn record_echo(&mut self, _: &[u8]) {}
    }

    fn armed(outcome: fn() -> Result<SelfInstall, String>) -> (SelfUpdate, Arc<AtomicUsize>) {
        let (update, commits, _) = armed_counting(outcome);
        (update, commits)
    }

    /// An armed [`SelfUpdate`], with the commits and the rollbacks its updater counts.
    fn armed_counting(
        outcome: fn() -> Result<SelfInstall, String>,
    ) -> (SelfUpdate, Arc<AtomicUsize>, Arc<AtomicUsize>) {
        let (update, commits, rollbacks, _) = armed_recording(outcome);
        (update, commits, rollbacks)
    }

    /// The records an updater was handed: whether the Server replied, and the Supervisors down.
    type Records = Arc<Mutex<Vec<(bool, Vec<String>)>>>;

    /// [`armed_counting`], with what its updater was handed to record in the marker.
    fn armed_recording(
        outcome: fn() -> Result<SelfInstall, String>,
    ) -> (SelfUpdate, Arc<AtomicUsize>, Arc<AtomicUsize>, Records) {
        let commits = Arc::new(AtomicUsize::new(0));
        let rollbacks = Arc::new(AtomicUsize::new(0));
        let records = Records::default();
        let mut update = SelfUpdate::default();
        update.arm(Fake {
            outcome,
            commits: commits.clone(),
            rollbacks: rollbacks.clone(),
            records: records.clone(),
        });
        (update, commits, rollbacks, records)
    }

    /// The marker records the reply and the named Supervisors that are down, as they change,
    /// until the deadline passes. What changes after it, as the run stops the Supervisors, is not
    /// recorded. A commit records nothing.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn the_marker_records_the_reply_and_the_supervisors_down_until_the_deadline() {
        let down = |names: &[&str]| names.iter().map(ToString::to_string).collect::<Vec<_>>();
        let (mut update, commits, _, records) = armed_recording(|| Ok(SelfInstall::Staged));
        let watch = update.watch_probation();

        update.supervisors_changed(&down(&["otelcol-0", "otelcol-1"]));
        update.server_answered(&down(&["otelcol-1"]));
        assert!(watch.pass(), "no commit came first");
        update.supervisors_changed(&down(&["otelcol-0", "otelcol-1"]));

        assert_eq!(
            *records.lock().expect("records"),
            vec![
                (false, down(&["otelcol-0", "otelcol-1"])),
                (true, down(&["otelcol-1"])),
            ]
        );
        assert_eq!(commits.load(Ordering::SeqCst), 0);

        let (mut update, commits, _, records) = armed_recording(|| Ok(SelfInstall::Staged));
        let _watch = update.watch_probation();
        update.server_answered(&[]);
        update.supervisors_changed(&down(&["otelcol-0"]));
        assert_eq!(commits.load(Ordering::SeqCst), 1);
        assert!(records.lock().expect("records").is_empty());
    }

    /// A version on probation that no reply reaches rolls back when its deadline passes: the
    /// watch passes, the updater points `current` back, and the run ends. A reply after it commits
    /// nothing.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn a_run_on_probation_without_a_reply_rolls_back_at_the_deadline() {
        let (mut update, commits, rollbacks) = armed_counting(|| Ok(SelfInstall::Staged));
        let watch = update.watch_probation();
        assert!(
            !update.roll_back_past_deadline(),
            "nothing to roll back before the deadline"
        );

        assert!(watch.pass(), "no reply came first");
        assert!(update.roll_back_past_deadline());
        assert_eq!(rollbacks.load(Ordering::SeqCst), 1);
        assert!(
            update.restart_requested(),
            "the run ends with the update's exit code"
        );
        assert!(!update.roll_back_past_deadline(), "and only once");

        update.server_answered(&[]);
        assert_eq!(commits.load(Ordering::SeqCst), 0);
    }

    /// A reply before the deadline commits the version as before, and the watch has ended: the
    /// deadline that comes later rolls nothing back.
    /// Verifies: CLT-self-update-deadline-server-fallback
    #[test]
    fn a_reply_before_the_deadline_commits_and_ends_the_watch() {
        let (mut update, commits, rollbacks) = armed_counting(|| Ok(SelfInstall::Staged));
        let watch = update.watch_probation();

        update.server_answered(&[]);
        assert_eq!(commits.load(Ordering::SeqCst), 1, "the reply commits");

        assert!(!watch.pass(), "the watch has ended");
        assert!(!update.roll_back_past_deadline());
        assert_eq!(rollbacks.load(Ordering::SeqCst), 0);
        assert!(!update.restart_requested());
    }

    #[test]
    fn only_the_first_answer_of_the_server_commits_a_probation() {
        let (mut update, commits) = armed(|| Ok(SelfInstall::Staged));
        update.server_answered(&[]);
        update.server_answered(&[]);
        assert_eq!(commits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_a_staged_install_ends_the_run() {
        let path = Path::new("staged");
        let (mut update, _) = armed(|| Ok(SelfInstall::AlreadyRunning));
        assert_eq!(
            update.install(path, "1.0.0", b"h", b"a", &[]),
            Ok(SelfInstall::AlreadyRunning)
        );
        assert!(!update.restart_requested());

        let (mut update, _) = armed(|| Err("no".into()));
        assert!(update.install(path, "1.0.0", b"h", b"a", &[]).is_err());
        assert!(!update.restart_requested());

        let (mut update, _) = armed(|| Ok(SelfInstall::Staged));
        assert_eq!(
            update.install(path, "1.0.0", b"h", b"a", &[]),
            Ok(SelfInstall::Staged)
        );
        assert!(update.restart_requested());
    }

    #[test]
    fn an_install_without_self_update_is_refused() {
        let mut update = SelfUpdate::default();
        assert_eq!(
            update.install(Path::new("staged"), "1.0.0", b"h", b"a", &[]),
            Err("self-update is not enabled".to_string())
        );
        assert!(!update.restart_requested());
    }
}
