//! The test helpers the contexts of `fleet` share: an Agent put into the fleet, a report, the
//! view of one Agent, labels, the list read a page at a time, a clock the test moves, and the cases
//! of a restart put back, a re-key and a forget, which run on each store. The tests
//! of `fleet-server-ha` use them through the feature `testing`, and reach through them the little
//! of the fleet's memory they read, which stays private otherwise (SRV-ha-server-own-crate §9).

use std::collections::{BTreeSet, HashSet};
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use hivevm_opamp::proto::{AgentToServer, AgentToServerFlags, ServerToAgent};

use crate::domain::agent_store::{Creation, Pin};
use crate::domain::configs::Revision;
use crate::domain::packages::Platform;
use crate::trust::revocation::Presented;

use super::{
    AgentDescription, AgentQuery, AgentRecord, AgentStore, AgentView, AppState, Arc, AtomicU64,
    BTreeMap, CertId, Clock, Duration, HashMap, InstanceUid, Mutex, PersistedAgent, Presence,
    Processed, Transport,
};
#[cfg(test)]
use super::{OnceLock, PackageId, PackageOffering, PackageStore, Placement, Revocations};

#[cfg(test)]
pub(super) fn insert(state: &AppState, record: AgentRecord) -> InstanceUid {
    let uid = InstanceUid::default();
    state.fleet.lock().expect("fleet lock").insert(uid, record);
    uid
}

/// Whether no one holds the fleet lock of `state`.
pub fn fleet_lock_is_free(state: &AppState) -> bool {
    state.fleet.try_lock().is_ok()
}

/// What `read` finds in the record `state` holds of the Agent `uid`; `None` for one it does not
/// hold.
pub fn in_memory<T>(
    state: &AppState,
    uid: &InstanceUid,
    read: impl FnOnce(&AgentRecord) -> T,
) -> Option<T> {
    state.fleet.lock().expect("fleet lock").get(uid).map(read)
}

/// Takes the Agent `uid` out of the memory of `state` alone, as no call of the Server does.
pub fn drop_from_memory(state: &AppState, uid: &InstanceUid) {
    state.fleet.lock().expect("fleet lock").remove(uid);
}

/// The Agents whose put-back of a restart `state` keeps for retry.
pub fn kept_restarts(state: &AppState) -> HashSet<InstanceUid> {
    let kept = state.kept.unput_restarts.lock().expect("restarts lock");
    kept.keys().copied().collect()
}

/// Whether `state` keeps what it last wrote of the presence of the Agent `uid`, and the count of
/// its last take.
pub fn presence_kept(state: &AppState, uid: &InstanceUid) -> (bool, bool) {
    let written = state.kept.presence_written.lock().expect("presence lock");
    (
        written.agents.contains_key(uid),
        written.takes.contains_key(uid),
    )
}

/// The records of the Agents that last arrived over `host`, as `state` reads them from its store.
pub fn arrived_over(
    state: &AppState,
    host: &str,
) -> Result<HashMap<InstanceUid, AgentRecord>, String> {
    state.arrived_over(host)
}

/// How often a report starts again before it is answered `Unavailable`.
pub const REPORT_ROUNDS: usize = super::session::REPORT_ROUNDS;

/// A full report for the persistence tests: description, capabilities, and a sequence number.
pub fn report(uid: &InstanceUid, sequence_num: u64) -> AgentToServer {
    AgentToServer {
        instance_uid: uid.as_bytes().to_vec(),
        sequence_num,
        capabilities: hivevm_opamp::proto::AgentCapabilities::ReportsStatus as u64,
        agent_description: Some(AgentDescription {
            identifying_attributes: vec![hivevm_opamp::attributes::string_attr(
                "service.name",
                "otelcol",
            )],
            ..Default::default()
        }),
        ..Default::default()
    }
}

pub fn organization(name: &str) -> crate::trust::revocation::SubjectValues {
    crate::trust::revocation::SubjectValues {
        organization: name.to_string(),
        ..Default::default()
    }
}

pub fn view(state: &AppState, uid: &InstanceUid) -> AgentView {
    state
        .snapshot()
        .into_iter()
        .find(|view| view.instance_uid == uid.to_string())
        .expect("in the view")
}

/// Stores labels past the check a label set passes, as a label written before its key was
/// reserved is stored.
fn label_unchecked(state: &AppState, uid: &InstanceUid, pairs: &[(&str, &str)]) {
    let set: BTreeMap<String, String> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    assert!(state.agent_store.set_labels(uid, &set).expect("stored"));
    let mut fleet = state.fleet.lock().expect("fleet lock");
    state.take_labels(&mut fleet, uid, set);
}

pub fn label(state: &AppState, uid: &InstanceUid, pairs: &[(&str, &str)]) {
    let set = pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect();
    if state.set_labels(uid, set).is_err() {
        panic!("labels refused");
    }
}

/// A clock the test moves.
pub struct Manual(pub Arc<AtomicU64>);

impl Clock for Manual {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// A full report from `uid` over a certificate naming `host`, at sequence number `seq`.
#[allow(clippy::too_many_arguments)]
pub fn report_listed(
    state: &AppState,
    host: &str,
    subject: crate::trust::revocation::SubjectValues,
    uid: InstanceUid,
    seq: u64,
    capabilities: u64,
    identifying: &[(&str, &str)],
    non_identifying: &[(&str, &str)],
) {
    let pairs = |pairs: &[(&str, &str)]| {
        pairs
            .iter()
            .map(|(key, value)| hivevm_opamp::attributes::string_attr(key, value))
            .collect()
    };
    let message = AgentToServer {
        instance_uid: uid.as_bytes().to_vec(),
        sequence_num: seq,
        capabilities,
        agent_description: Some(AgentDescription {
            identifying_attributes: pairs(identifying),
            non_identifying_attributes: pairs(non_identifying),
        }),
        ..Default::default()
    };
    state.process_presented(
        message,
        Transport::Http,
        None,
        Some(&Presented {
            id: CertId::new(b"CA", host),
            host: Some(host.to_string()),
            subject_values: subject,
            not_after_ms: u64::MAX,
            key_fingerprint: String::new(),
        }),
    );
}

/// The Agents `filter` admits in the order of `sort`, read a page of two at a time, and the
/// count every page names.
pub fn listed(
    state: &AppState,
    filter: crate::domain::listing::AgentFilter,
    sort: crate::domain::listing::AgentSort,
    descending: bool,
) -> Vec<InstanceUid> {
    let mut query = AgentQuery {
        filter,
        sort,
        descending,
        after: None,
        limit: 2,
    };
    let mut seen = Vec::new();
    let mut totals = BTreeSet::new();
    loop {
        let page = state.list_agents(&query).expect("a page");
        assert!(page.agents.len() <= 2);
        totals.insert(page.total);
        seen.extend(
            page.agents
                .iter()
                .map(|view| InstanceUid::parse(&view.instance_uid).expect("uid")),
        );
        match page.next {
            Some(next) => query.after = Some(next),
            None => break,
        }
    }
    assert_eq!(
        totals,
        BTreeSet::from([seen.len()]),
        "every page counts all"
    );
    seen
}

/// A fleet delivering `otelcol@1.0.0`, uploaded and signed for linux/amd64 and held by the
/// `stable` channel that claims every `otelcol`, with a host register.
#[cfg(test)]
pub(super) fn delivering_fleet(dir: &std::path::Path) -> (AppState, Arc<Revocations>, PackageId) {
    let store = PackageStore::open(dir.join("packages")).expect("store");
    let id = PackageId::new("otelcol", "1.0.0").expect("id");
    store.create(&id).expect("create");
    store
        .put_entry(&id, &linux(), b"v1".to_vec())
        .expect("entry");
    let revocations = Arc::new(
        Revocations::open(
            Box::new(crate::stores::fs::FsLedgerStore::open(dir).expect("ledger")),
            Arc::new(crate::clock::SystemClock),
            Vec::new(),
        )
        .expect("revocations"),
    );
    let state = AppState::new(dir.join("configs"))
        .expect("state")
        .with_packages(Some(
            PackageOffering::new(&dir.join("packages"), store).expect("offering"),
        ))
        .with_revocations(Some(revocations.clone()));
    state
        .deployment_store()
        .expect("deployments")
        .put(
            "stable",
            BTreeMap::from([("service.name".to_string(), "otelcol".to_string())]),
        )
        .expect("deployment");
    put_signed(&state, &id);
    (state, revocations, id)
}

pub fn linux() -> Platform {
    Platform::new("linux", "amd64").expect("platform")
}

/// Signs `id` for linux/amd64 and puts it into the `stable` channel — saved, released to nobody.
#[cfg(test)]
pub(super) fn put_signed(state: &AppState, id: &PackageId) {
    state
        .put_package_entry_signature(id, &linux(), vec![1; 64])
        .expect("signature");
    state
        .put_deployment_package("stable", id, true)
        .expect("package");
}

/// A top-level revision of `text` for the Agent type `report` describes.
pub fn body(text: &str) -> Revision {
    Revision {
        body: text.to_string(),
        role: String::new(),
        service_name: "otelcol".to_string(),
    }
}

/// A fleet whose host register is kept in `dir`, so a reopen restores both.
#[cfg(test)]
pub(super) fn hosted_fleet(dir: &std::path::Path) -> AppState {
    let revocations = Arc::new(
        Revocations::open(
            Box::new(crate::stores::fs::FsLedgerStore::open(dir).expect("ledger")),
            Arc::new(crate::clock::SystemClock),
            Vec::new(),
        )
        .expect("revocations"),
    );
    AppState::new(dir.join("configs"))
        .expect("state")
        .with_revocations(Some(revocations))
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
pub(super) fn record_with(capabilities: u64) -> AgentRecord {
    AgentRecord {
        sequence_num: 1,
        capabilities,
        description: None,
        health: None,
        effective_config: None,
        remote_config_status: None,
        transport: Transport::WebSocket,
        connected: false,
        last_seen_ms: now_ms(),
        restart_pending: false,
        last_command: None,
        available_components: None,
        components_demanded: None,
        connection_settings_status: None,
        package_statuses: None,
        owner: None,
        carried_ms: 0,
        heard: false,
        labels: BTreeMap::new(),
        host: None,
        certificate: None,
        placement: Placement::default(),
        holder: None,
        assignment: None,
    }
}

/// Whether the record `stored` holds of `uid` has a restart queued; `None` without a record.
pub fn queued(stored: &dyn AgentStore, uid: &InstanceUid) -> Option<bool> {
    stored
        .get(uid)
        .expect("get")
        .map(|record| record.restart_pending)
}

/// A full report from `uid` describing itself with `pairs`, over a certificate naming `host`
/// whose subject carries `subject`.
pub fn report_over(
    state: &AppState,
    host: &str,
    subject: crate::trust::revocation::SubjectValues,
    uid: InstanceUid,
    pairs: &[(&str, &str)],
) -> Processed {
    let mut message = report(&uid, 1);
    message
        .agent_description
        .as_mut()
        .expect("described")
        .non_identifying_attributes = pairs
        .iter()
        .map(|(key, value)| hivevm_opamp::attributes::string_attr(key, value))
        .collect();
    state.process_presented(
        message,
        Transport::Http,
        None,
        Some(&Presented {
            id: CertId::new(b"CA", host),
            host: Some(host.to_string()),
            subject_values: subject,
            not_after_ms: u64::MAX,
            key_fingerprint: String::new(),
        }),
    )
}

pub fn restartable(uid: &InstanceUid, sequence_num: u64) -> AgentToServer {
    let mut msg = report(uid, sequence_num);
    msg.capabilities |= hivevm_opamp::proto::AgentCapabilities::AcceptsRestartCommand as u64;
    msg
}

/// A store passing every call to `inner`, whose next reads of one record can be made to fail,
/// and which can run an act once right after a read of one record: what lets a test place
/// another instance's write between the read and what is done with it. It counts the reads of
/// one record and the reads of several, and its re-keys can be made to fail.
pub struct Hooked {
    inner: Box<dyn AgentStore>,
    pub failing_gets: Arc<AtomicU64>,
    pub after_get: Arc<Mutex<Option<Act>>>,
    /// What runs once after a batched read of records, before it is answered.
    pub after_get_many: Arc<Mutex<Option<Act>>>,
    pub loads: Arc<AtomicU64>,
    pub whole_queries: Arc<AtomicU64>,
    pub failing_rekeys: Arc<std::sync::atomic::AtomicBool>,
    /// Re-keys written whose answer is then lost, as a connection dropped after the commit.
    pub losing_rekeys: Arc<std::sync::atomic::AtomicBool>,
    /// Read backs of a re-key that fail, as a database that does not answer.
    pub failing_moved: Arc<std::sync::atomic::AtomicBool>,
    /// The read backs of a re-key asked for.
    pub moved_reads: Arc<AtomicU64>,
    pub after_holders: Arc<Mutex<Option<Act>>>,
    /// Takes written whose answer is then lost, as a connection dropped after the commit.
    pub losing_takes: Arc<std::sync::atomic::AtomicBool>,
    /// Takes refused before anything is written, as a database that does not answer.
    pub failing_takes: Arc<std::sync::atomic::AtomicBool>,
    /// What runs once after a presence batch committed, before its answers are applied.
    pub after_presence: Arc<Mutex<Option<Act>>>,
    /// The reads of holders and counts, and what runs once before and after the next of them.
    pub takes_reads: Arc<AtomicU64>,
    pub before_takes: Arc<Mutex<Option<Act>>>,
    pub after_takes: Arc<Mutex<Option<Act>>>,
    /// Restarts set queued, by a request or a put-back, that fail, as a database that does not
    /// answer, and how many were asked for.
    pub failing_restarts: Arc<std::sync::atomic::AtomicBool>,
    pub restarts_set: Arc<AtomicU64>,
    /// What runs before every call to the store, given the call and the Agent it names.
    pub probe: Arc<Mutex<Option<Probe>>>,
    /// What runs once after a take committed, before it is answered.
    pub after_take: Arc<Mutex<Option<Act>>>,
    /// What runs once after a re-key committed, before it is answered.
    pub after_rekey: Arc<Mutex<Option<Act>>>,
    /// What runs once after a queued restart was cleared, before the clear is answered.
    pub after_clear: Arc<Mutex<Option<Act>>>,
}

/// What [`Hooked`] runs once after a read.
pub type Act = Box<dyn FnOnce() + Send>;

/// What [`Hooked`] runs before every call to the store.
pub type Probe = Arc<dyn Fn(&'static str, Option<&InstanceUid>) + Send + Sync>;

/// Runs the probe set in `probe`, if one is, for `call` naming `uid`.
fn probed(probe: &Mutex<Option<Probe>>, call: &'static str, uid: Option<&InstanceUid>) {
    let probe = probe.lock().expect("hook lock").clone();
    if let Some(probe) = probe {
        probe(call, uid);
    }
}

impl Hooked {
    pub fn new(inner: Box<dyn AgentStore>) -> Self {
        Hooked {
            inner,
            failing_gets: Arc::new(AtomicU64::new(0)),
            after_get: Arc::new(Mutex::new(None)),
            after_get_many: Arc::new(Mutex::new(None)),
            loads: Arc::new(AtomicU64::new(0)),
            whole_queries: Arc::new(AtomicU64::new(0)),
            failing_rekeys: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            losing_rekeys: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            failing_moved: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            moved_reads: Arc::new(AtomicU64::new(0)),
            after_holders: Arc::new(Mutex::new(None)),
            losing_takes: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            failing_takes: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            after_presence: Arc::new(Mutex::new(None)),
            takes_reads: Arc::new(AtomicU64::new(0)),
            before_takes: Arc::new(Mutex::new(None)),
            after_takes: Arc::new(Mutex::new(None)),
            failing_restarts: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            restarts_set: Arc::new(AtomicU64::new(0)),
            probe: Arc::new(Mutex::new(None)),
            after_take: Arc::new(Mutex::new(None)),
            after_rekey: Arc::new(Mutex::new(None)),
            after_clear: Arc::new(Mutex::new(None)),
        }
    }
}

impl AgentStore for Hooked {
    fn load(&self) -> Result<HashMap<InstanceUid, PersistedAgent>, String> {
        self.loads.fetch_add(1, Ordering::SeqCst);
        self.inner.load()
    }
    fn get(&self, uid: &InstanceUid) -> Result<Option<PersistedAgent>, String> {
        probed(&self.probe, "get", Some(uid));
        let failing = self
            .failing_gets
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
            .is_ok();
        if failing {
            return Err("the read is held back".to_string());
        }
        let got = self.inner.get(uid);
        let after = self.after_get.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        got
    }
    fn get_many(
        &self,
        uids: &[InstanceUid],
    ) -> Result<HashMap<InstanceUid, PersistedAgent>, String> {
        probed(&self.probe, "get_many", None);
        let got = self.inner.get_many(uids);
        let after = self.after_get_many.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        got
    }
    fn query(
        &self,
        only: Option<&[InstanceUid]>,
    ) -> Result<Vec<(InstanceUid, crate::domain::agent_store::StoredAgent)>, String> {
        if only.is_none() {
            self.whole_queries.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.query(only)
    }
    fn query_page(
        &self,
        query: &crate::domain::agent_store::PageQuery<'_>,
    ) -> Result<crate::domain::agent_store::AgentPage, String> {
        probed(&self.probe, "query_page", None);
        self.inner.query_page(query)
    }
    fn reported_values(
        &self,
        limit: usize,
    ) -> Result<crate::domain::agent_store::ReportedValues, String> {
        self.inner.reported_values(limit)
    }
    fn is_shared(&self) -> bool {
        self.inner.is_shared()
    }
    fn put(&self, uid: &InstanceUid, record: &PersistedAgent) -> Result<(), String> {
        self.inner.put(uid, record)
    }
    fn write_report(&self, uid: &InstanceUid, record: &PersistedAgent) -> Result<bool, String> {
        probed(&self.probe, "write_report", Some(uid));
        self.inner.write_report(uid, record)
    }
    fn write_report_unless_held_elsewhere(
        &self,
        uid: &InstanceUid,
        record: &PersistedAgent,
        holder: Option<&str>,
        take: Option<u64>,
    ) -> Result<bool, String> {
        self.inner
            .write_report_unless_held_elsewhere(uid, record, holder, take)
    }
    fn create_within(
        &self,
        uid: &InstanceUid,
        record: &PersistedAgent,
        max_records: usize,
    ) -> Result<Creation, String> {
        probed(&self.probe, "create_within", Some(uid));
        self.inner.create_within(uid, record, max_records)
    }
    fn set_labels(
        &self,
        uid: &InstanceUid,
        labels: &BTreeMap<String, String>,
    ) -> Result<bool, String> {
        self.inner.set_labels(uid, labels)
    }
    fn set_restart_pending(
        &self,
        uid: &InstanceUid,
        pending: bool,
    ) -> Result<Option<bool>, String> {
        probed(&self.probe, "set_restart_pending", Some(uid));
        if pending {
            self.restarts_set.fetch_add(1, Ordering::SeqCst);
            if self.failing_restarts.load(Ordering::SeqCst) {
                return Err("the restart is held back".to_string());
            }
        }
        let set = self.inner.set_restart_pending(uid, pending);
        if !pending {
            let after = self.after_clear.lock().expect("hook lock").take();
            if let Some(after) = after {
                after();
            }
        }
        set
    }
    fn queue_restart(
        &self,
        uid: &InstanceUid,
        command: &crate::domain::commands::LastCommand,
    ) -> Result<bool, String> {
        probed(&self.probe, "queue_restart", Some(uid));
        self.restarts_set.fetch_add(1, Ordering::SeqCst);
        if self.failing_restarts.load(Ordering::SeqCst) {
            return Err("the restart is held back".to_string());
        }
        self.inner.queue_restart(uid, command)
    }
    fn clear_restart_of(&self, uid: &InstanceUid, command_id: &str) -> Result<bool, String> {
        if self.failing_restarts.load(Ordering::SeqCst) {
            return Err("the clear is held back".to_string());
        }
        self.inner.clear_restart_of(uid, command_id)
    }
    fn update_command(
        &self,
        uid: &InstanceUid,
        command: &crate::domain::commands::LastCommand,
    ) -> Result<bool, String> {
        self.inner.update_command(uid, command)
    }
    fn remove(&self, uid: &InstanceUid) -> Result<(), String> {
        self.inner.remove(uid)
    }
    fn write_presence(
        &self,
        holder: &str,
        presence: &[(InstanceUid, Presence, Option<u64>)],
    ) -> Result<HashMap<InstanceUid, u64>, String> {
        let written = self.inner.write_presence(holder, presence);
        let after = self.after_presence.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        written
    }
    fn takes(
        &self,
        uids: &[InstanceUid],
    ) -> Result<HashMap<InstanceUid, (Option<String>, u64)>, String> {
        self.takes_reads.fetch_add(1, Ordering::SeqCst);
        let before = self.before_takes.lock().expect("hook lock").take();
        if let Some(before) = before {
            before();
        }
        let takes = self.inner.takes(uids);
        let after = self.after_takes.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        takes
    }
    fn remove_if_silent(
        &self,
        uid: &InstanceUid,
        silent_before_ms: u64,
    ) -> Result<Option<crate::domain::agent_store::Silenced>, String> {
        self.inner.remove_if_silent(uid, silent_before_ms)
    }
    fn take(
        &self,
        uid: &InstanceUid,
        holder: &str,
        last_seen_ms: u64,
    ) -> Result<Option<crate::domain::agent_store::Taken>, String> {
        probed(&self.probe, "take", Some(uid));
        if self.failing_takes.load(Ordering::SeqCst) {
            return Err("the take is not written".to_string());
        }
        let taken = self.inner.take(uid, holder, last_seen_ms);
        let after = self.after_take.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        if self.losing_takes.load(Ordering::SeqCst) {
            return Err("the answer of the take is lost".to_string());
        }
        taken
    }
    fn holders(
        &self,
        uids: &[InstanceUid],
    ) -> Result<HashMap<InstanceUid, Option<String>>, String> {
        probed(&self.probe, "holders", None);
        let holders = self.inner.holders(uids);
        let after = self.after_holders.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        holders
    }
    fn rekey(
        &self,
        old: &InstanceUid,
        new: &InstanceUid,
        record: &PersistedAgent,
    ) -> Result<(), String> {
        probed(&self.probe, "rekey", Some(old));
        if self.failing_rekeys.load(Ordering::SeqCst) {
            return Err("the move is held back".to_string());
        }
        self.inner.rekey(old, new, record)?;
        let after = self.after_rekey.lock().expect("hook lock").take();
        if let Some(after) = after {
            after();
        }
        if self.losing_rekeys.load(Ordering::SeqCst) {
            return Err("the move's answer is lost".to_string());
        }
        Ok(())
    }
    fn moved(&self, old: &InstanceUid, new: &InstanceUid) -> Result<bool, String> {
        probed(&self.probe, "moved", Some(old));
        self.moved_reads.fetch_add(1, Ordering::SeqCst);
        if self.failing_moved.load(Ordering::SeqCst) {
            return Err("the read back is held back".to_string());
        }
        self.inner.moved(old, new)
    }
    fn release(
        &self,
        revisions: &[crate::domain::configs::Pinned],
        agents: &[(InstanceUid, PersistedAgent)],
    ) -> Result<Vec<InstanceUid>, String> {
        self.inner.release(revisions, agents)
    }
    fn pinning(&self, pin: Pin<'_>) -> usize {
        self.inner.pinning(pin)
    }
    fn referenced_revisions(&self, name: &str) -> BTreeSet<String> {
        self.inner.referenced_revisions(name)
    }
}

/// A Deployment `early`, selecting `ring=early`, that holds a Configuration for `otelcol`.
pub fn aim_at_the_early_ring(state: &AppState) {
    state
        .save_configuration(
            "collector",
            Revision {
                body: "receivers: {}\n".to_string(),
                role: String::new(),
                service_name: "otelcol".to_string(),
            },
        )
        .expect("save");
    state
        .deployment_store()
        .expect("deployments")
        .put(
            "early",
            BTreeMap::from([("ring".to_string(), "early".to_string())]),
        )
        .expect("deployment");
    state
        .put_deployment_configuration("early", "collector")
        .expect("hold it");
}

/// A certificate of `host`.
pub fn of_host(host: &str) -> Presented {
    Presented {
        id: CertId::new(b"CA", host),
        host: Some(host.to_string()),
        subject_values: crate::trust::revocation::SubjectValues::default(),
        not_after_ms: u64::MAX,
        key_fingerprint: String::new(),
    }
}

/// A state on files with a host register whose writes of the Hosts run `probe` first, and the
/// state `probe` may reach once it is made.
#[cfg(test)]
pub(super) fn with_probed_register(
    dir: &std::path::Path,
    probe: Probe,
    of: &Arc<OnceLock<std::sync::Weak<AppState>>>,
) -> Arc<AppState> {
    let revocations = Arc::new(
        Revocations::open(
            Box::new(ProbedLedger {
                inner: Box::new(crate::stores::fs::FsLedgerStore::open(dir).expect("ledger")),
                probe,
            }),
            Arc::new(crate::clock::SystemClock),
            Vec::new(),
        )
        .expect("revocations"),
    );
    let state = Arc::new(
        AppState::new(dir.join("configs"))
            .expect("state")
            .with_revocations(Some(revocations)),
    );
    of.set(Arc::downgrade(&state)).expect("set once");
    state
}

pub const LEASE_A: &str = "00000000-0000-7000-8000-00000000000a";

pub const LEASE_B: &str = "00000000-0000-7000-8000-00000000000b";

/// Waits until `done`, and fails naming `what` after 30 seconds without.
pub fn until(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A ledger store that runs a probe before each write a report makes of the host register:
/// binding an `instance_uid`, writing a Host and moving a binding.
pub struct ProbedLedger {
    pub inner: Box<dyn crate::trust::revocation::LedgerStore>,
    pub probe: Probe,
}

impl crate::trust::revocation::LedgerStore for ProbedLedger {
    fn read_issued(
        &self,
        id: &crate::trust::revocation::CertId,
    ) -> Result<Option<crate::trust::revocation::Issued>, String> {
        self.inner.read_issued(id)
    }
    fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
        self.inner.host_holds(host, issuers)
    }

    fn load(&self) -> Result<crate::trust::revocation::Ledger, String> {
        self.inner.load()
    }
    fn put_issued(&self, issued: &crate::trust::revocation::Issued) -> Result<(), String> {
        self.inner.put_issued(issued)
    }
    fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
        self.inner.remove_issued(id, now_ms)
    }
    fn register_issued(
        &self,
        issued: &crate::trust::revocation::Issued,
        bounds: &crate::trust::revocation::RegisterBounds,
    ) -> Result<crate::trust::revocation::Registered, String> {
        self.inner.register_issued(issued, bounds)
    }
    fn register_minting(
        &self,
        issued: &crate::trust::revocation::Issued,
        bounds: &crate::trust::revocation::RegisterBounds,
        mint: Option<(&str, &crate::trust::revocation::Host)>,
        bootstrap: Option<&CertId>,
    ) -> Result<crate::trust::revocation::Registered, String> {
        self.inner.register_minting(issued, bounds, mint, bootstrap)
    }
    fn add_revocation(
        &self,
        entry: &crate::trust::revocation::Revocation,
        bound: usize,
    ) -> Result<crate::trust::revocation::Added, String> {
        self.inner.add_revocation(entry, bound)
    }
    fn list_version(&self) -> Option<u64> {
        self.inner.list_version()
    }
    fn remove_revocation(&self, id: &str) -> Result<bool, String> {
        self.inner.remove_revocation(id)
    }
    fn bind(
        &self,
        instance_uid: &str,
        host: &str,
    ) -> Result<crate::trust::revocation::Bound, String> {
        (self.probe)("bind", None);
        self.inner.bind(instance_uid, host)
    }
    fn bind_seen(
        &self,
        instance_uid: &str,
        host: &str,
        row: &crate::trust::revocation::Host,
    ) -> Result<crate::trust::revocation::Bound, String> {
        (self.probe)("bind_seen", None);
        self.inner.bind_seen(instance_uid, host, row)
    }
    fn unbind(&self, instance_uid: &str) -> Result<Option<String>, String> {
        self.inner.unbind(instance_uid)
    }
    fn rebind(
        &self,
        old: &str,
        new: &str,
    ) -> Result<Option<(String, crate::trust::revocation::Bound)>, String> {
        (self.probe)("rebind", None);
        self.inner.rebind(old, new)
    }
    fn unbind_host(&self, host: &str) -> Result<(), String> {
        self.inner.unbind_host(host)
    }
    fn writes_hosts_by_act(&self) -> bool {
        self.inner.writes_hosts_by_act()
    }
    fn write_host_act(&self, act: &crate::trust::revocation::HostAct) -> Result<bool, String> {
        (self.probe)("write_host_act", None);
        self.inner.write_host_act(act)
    }
    fn save_hosts(
        &self,
        hosts: &BTreeMap<String, crate::trust::revocation::Host>,
    ) -> Result<(), String> {
        (self.probe)("save_hosts", None);
        self.inner.save_hosts(hosts)
    }
}

pub const C1: InstanceUid = InstanceUid([0xa1; 16]);

pub const A1: InstanceUid = InstanceUid([0xa2; 16]);

pub const A2: InstanceUid = InstanceUid([0xa3; 16]);

pub const CB: InstanceUid = InstanceUid([0xa5; 16]);

pub const B1: InstanceUid = InstanceUid([0xa6; 16]);

pub const B2: InstanceUid = InstanceUid([0xa7; 16]);

/// A fleet of six on `state`, its clock at `now`: on Host `h1` (organization `acme`) a Client
/// Agent labelled `ring=early` and an Agent `web-1`; on `h2` an Agent `web-2` reporting
/// `env=prod` and labelled `ring=solo`; behind the Gateway `gw` a Client Agent of machine `m9`
/// labelled `ring=late`, an Agent `db-1` of that machine, and an Agent of machine `m8`. `web-1`
/// and `db-1` promise heartbeats and fall silent; `web-2` promises them and reports again.
pub fn listed_fleet(state: &AppState, now: &AtomicU64) {
    let heartbeat = hivevm_opamp::proto::AgentCapabilities::ReportsStatus as u64
        | hivevm_opamp::proto::AgentCapabilities::ReportsHeartbeat as u64;
    let status = hivevm_opamp::proto::AgentCapabilities::ReportsStatus as u64;
    let none = crate::trust::revocation::SubjectValues::default;
    let client = [("supervisor.kind.otelcol", "true")];
    report_listed(
        state,
        "h1",
        organization("acme"),
        C1,
        5,
        status,
        &[("service.name", "fleet-agent")],
        &[("supervisor.kind.otelcol", "true"), ("host.name", "m1")],
    );
    report_listed(
        state,
        "h1",
        organization("acme"),
        A1,
        3,
        heartbeat,
        &[("service.name", "otelcol")],
        &[("service.instance.name", "web-1")],
    );
    report_listed(
        state,
        "h2",
        organization("other"),
        A2,
        9,
        heartbeat,
        &[("service.name", "otelcol")],
        &[("service.instance.name", "web-2"), ("env", "prod")],
    );
    report_listed(
        state,
        "gw",
        none(),
        CB,
        7,
        status,
        &[("service.name", "fleet-agent")],
        &[client[0], ("host.name", "m9")],
    );
    assert_eq!(state.set_gateway("gw", true), Ok(true));
    report_listed(
        state,
        "gw",
        none(),
        B1,
        1,
        heartbeat,
        &[("service.name", "otelcol")],
        &[("service.instance.name", "db-1"), ("host.name", "m9")],
    );
    report_listed(
        state,
        "gw",
        none(),
        B2,
        2,
        status,
        &[("service.name", "otelcol")],
        &[("host.name", "m8")],
    );
    label(state, &C1, &[("ring", "early")]);
    label(state, &A2, &[("ring", "solo")]);
    label(state, &CB, &[("ring", "late")]);
    now.fetch_add(600_000, Ordering::SeqCst);
    report_listed(
        state,
        "h2",
        organization("other"),
        A2,
        10,
        heartbeat,
        &[("service.name", "otelcol")],
        &[
            ("service.instance.name", "web-2"),
            ("env", "prod"),
            ("fresh", "yes"),
        ],
    );
}

/// The same queries over the same fleet: filtered on what the UI searches, on a Selector that
/// matches a Host value, a reported attribute, a label and a label inherited from a Client
/// Agent, behind a Gateway too, on staleness, the type and the Host an Agent arrived over, and
/// ordered by each key with ties broken by Instance UID, a page at a time.
pub fn the_list_answers(state: &AppState) {
    use crate::domain::listing::{AgentFilter, AgentSort, HolderFilter};
    let only = |filter: AgentFilter| {
        let mut found = listed(state, filter, AgentSort::Name, false);
        found.sort_by_key(|uid| uid.0);
        found
    };
    let selector = |pairs: &[(&str, &str)]| AgentFilter {
        selector: pairs
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect(),
        ..AgentFilter::default()
    };
    let q = |text: &str| AgentFilter {
        q: Some(text.to_string()),
        ..AgentFilter::default()
    };
    assert_eq!(
        only(selector(&[("ring", "early")])),
        [C1, A1],
        "own and inherited"
    );
    assert_eq!(
        only(selector(&[("ring", "late")])),
        [CB, B1],
        "behind a Gateway"
    );
    assert_eq!(only(selector(&[("ring", "solo")])), [A2]);
    assert_eq!(
        only(selector(&[("fleet.host.organization", "acme")])),
        [C1, A1]
    );
    assert_eq!(only(selector(&[("env", "prod")])), [A2]);
    assert_eq!(
        only(selector(&[("host.name", "m9"), ("ring", "late")])),
        [CB, B1]
    );
    assert_eq!(only(selector(&[("env", "staging")])), []);
    assert_eq!(only(q("ring=late")), [CB, B1]);
    assert_eq!(only(q("acme")), [C1, A1], "the Host's values");
    assert_eq!(only(q("web-")), [A1, A2]);
    assert_eq!(only(q("fresh=yes")), [A2]);
    assert_eq!(
        only(AgentFilter {
            service_name: Some("otelcol".to_string()),
            ..AgentFilter::default()
        }),
        [A1, A2, B1, B2]
    );
    assert_eq!(
        only(AgentFilter {
            stale: Some(true),
            ..AgentFilter::default()
        }),
        [A1, B1]
    );
    assert_eq!(
        only(AgentFilter {
            arrived_over: Some("gw".to_string()),
            ..AgentFilter::default()
        }),
        [CB, B1, B2]
    );
    assert_eq!(
        only(AgentFilter {
            holder: Some(HolderFilter::Instance("elsewhere".to_string())),
            ..AgentFilter::default()
        }),
        []
    );
    assert_eq!(
        only(AgentFilter {
            holder: Some(HolderFilter::None),
            ..AgentFilter::default()
        }),
        [C1, A1, A2, CB, B1, B2]
    );
    let all = AgentFilter::default;
    assert_eq!(
        listed(state, all(), AgentSort::Name, false),
        [B1, C1, CB, B2, A1, A2],
        "db-1, fleet-agent twice by Instance UID, otelcol, web-1, web-2"
    );
    assert_eq!(
        listed(state, all(), AgentSort::Name, true),
        [A2, A1, B2, C1, CB, B1],
        "a tie keeps its Instance UIDs in their order"
    );
    assert_eq!(
        listed(state, all(), AgentSort::Seq, false),
        [B1, B2, A1, C1, CB, A2]
    );
    assert_eq!(
        listed(state, all(), AgentSort::Seen, true)[0],
        A2,
        "heard last"
    );
    let views: BTreeMap<String, AgentView> = state
        .list_agents(&AgentQuery {
            limit: 10,
            ..AgentQuery::default()
        })
        .expect("all")
        .agents
        .into_iter()
        .map(|view| (view.instance_uid.clone(), view))
        .collect();
    let b1 = &views[&B1.to_string()];
    assert_eq!(
        b1.inherited_labels.get("ring").map(String::as_str),
        Some("late")
    );
    assert_eq!(b1.client_agent, CB.to_string());
    assert_eq!(views[&A1.to_string()].client_agent, C1.to_string());
    assert!(views[&B2.to_string()].client_agent.is_empty());
    assert!(views
        .values()
        .all(|view| view.holder.is_empty() && view.holder_host.is_empty()));
    let values = state.reported_values().expect("values");
    assert_eq!(
        values.pairs,
        [
            "env=prod",
            "fresh=yes",
            "host.name=m1",
            "host.name=m8",
            "host.name=m9",
            "service.instance.name=db-1",
            "service.instance.name=web-1",
            "service.instance.name=web-2",
            "service.name=fleet-agent",
            "service.name=otelcol",
            "supervisor.kind.otelcol=true",
        ]
    );
    assert_eq!(values.service_names, ["fleet-agent", "otelcol"]);

    // A label stored under a key no label may set, as one written before the key was
    // reserved, matches nothing: only a report can say a Client requires both signatures
    // (SEC-post-quantum-hybrid §26).
    let hybrid = (
        fleet_protocol::package::SIGNATURE_ATTRIBUTE,
        fleet_protocol::package::SIGNATURE_HYBRID,
    );
    label_unchecked(state, &B2, &[hybrid]);
    assert_eq!(
        only(selector(&[hybrid])),
        [],
        "a stored reserved label matches nothing"
    );
}

/// A restart whose command was not sent is queued again, on a lease that lapsed meanwhile
/// too, and the Agent's next connection is sent it, once; a message that carries no restart
/// leaves nothing queued. Run on each store.
pub fn a_restart_whose_send_failed_is_queued_again(state: &AppState, stored: &dyn AgentStore) {
    let uid = InstanceUid([0x30; 16]);
    let restartable = |sequence_num| {
        let mut msg = report(&uid, sequence_num);
        msg.capabilities |= hivevm_opamp::proto::AgentCapabilities::AcceptsRestartCommand as u64;
        msg
    };
    state.process(restartable(1), Transport::WebSocket, Some(1));
    let Ok(id) = state.request_restart(&uid) else {
        panic!("queued")
    };
    let command = state.restart_command_for(&uid, 1).expect("sent");
    // Where the last command stands, as the store holds it (opamp-spec v0.21.0).
    let stands = || {
        stored
            .get(&uid)
            .expect("get")
            .expect("stored")
            .last_command
            .map(|command| (command.id, command.state.as_str()))
    };
    assert_eq!(stands(), Some((id.clone(), "sent")));
    assert!(
        !stored
            .get(&uid)
            .expect("get")
            .expect("stored")
            .restart_pending
    );

    state.unsent(&ServerToAgent {
        instance_uid: uid.as_bytes().to_vec(),
        ..Default::default()
    });
    assert!(
        !stored
            .get(&uid)
            .expect("get")
            .expect("stored")
            .restart_pending,
        "a message without the command queues nothing"
    );

    let mut pushes = state.subscribe();
    pushes.mark_unchanged();
    state.answer_while(|| false);
    state.unsent(&command);
    state.answer_while(|| true);
    assert!(
        pushes.has_changed().expect("pushes"),
        "a session that carries the Agent now is told"
    );
    state.mark_disconnected(&[uid], 1);
    assert!(
        stored
            .get(&uid)
            .expect("get")
            .expect("stored")
            .restart_pending,
        "queued again"
    );
    assert_eq!(stands(), Some((id.clone(), "queued")), "and shown so");

    let reply = state
        .process(restartable(2), Transport::WebSocket, Some(2))
        .reply;
    assert_eq!(
        reply.command.map(|c| (c.r#type, c.command_id)),
        Some((
            hivevm_opamp::proto::CommandType::Restart as i32,
            uuid::Uuid::parse_str(&id)
                .expect("uuid")
                .as_bytes()
                .to_vec()
        )),
        "the next connection is sent it, under its identifier"
    );
    assert_eq!(stands(), Some((id.clone(), "sent")));
    let reply = state
        .process(restartable(3), Transport::WebSocket, Some(2))
        .reply;
    assert!(reply.command.is_none(), "once");
    assert!(
        !stored
            .get(&uid)
            .expect("get")
            .expect("stored")
            .restart_pending
    );
}

/// An instance whose put-backs of restarts fail until `failing` is cleared, on files under `dir`,
/// with the store it writes and a second handle on that store, as another instance writes it.
pub fn with_failing_restarts(
    dir: &std::path::Path,
) -> (
    AppState,
    Arc<std::sync::atomic::AtomicBool>,
    crate::stores::fs::FsAgentStore,
) {
    let hooked = Hooked::new(Box::new(
        crate::stores::fs::FsAgentStore::open(dir).expect("open"),
    ));
    let failing = hooked.failing_restarts.clone();
    let state = AppState::with_stores(
        Box::new(hooked),
        Box::new(crate::stores::fs::FsConfigBackend::open(dir).expect("configs")),
        Box::new(crate::clock::SystemClock),
    )
    .expect("state");
    let stored = crate::stores::fs::FsAgentStore::open(dir).expect("open");
    (state, failing, stored)
}

/// A restart request the store refuses answers an error and leaves the record without the
/// command and without the pending restart, in the store and in memory; one asked again once the
/// store answers writes both. Run on each store.
pub fn a_restart_request_the_store_refuses_queues_nothing(
    state: &AppState,
    failing: &std::sync::atomic::AtomicBool,
    stored: &dyn AgentStore,
) {
    let uid = InstanceUid([0x3e; 16]);
    state.process(restartable(&uid, 1), Transport::WebSocket, Some(1));
    failing.store(true, Ordering::SeqCst);
    let refused = state.request_restart(&uid);
    failing.store(false, Ordering::SeqCst);
    assert!(
        matches!(refused, Err(crate::fleet::RestartError::Storage(_))),
        "the request answers the store's error"
    );
    let record = stored.get(&uid).expect("get").expect("stored");
    assert_eq!(record.last_command, None, "no command is left queued");
    assert!(!record.restart_pending, "no restart is left queued");
    let held = in_memory(state, &uid, |record| {
        (record.restart_pending, record.last_command.clone())
    });
    assert_eq!(held, Some((false, None)), "nor in memory");
    assert!(
        state.restart_command_for(&uid, 1).is_none(),
        "nothing is sent"
    );

    let Ok(id) = state.request_restart(&uid) else {
        panic!("queued")
    };
    let record = stored.get(&uid).expect("get").expect("stored");
    assert!(record.restart_pending, "queued");
    assert_eq!(record.last_command.map(|command| command.id), Some(id));
}

/// A restart whose send was seen to fail, put back, then reported on by the Agent under its
/// identifier with each status in turn, a fresh Agent for each: the Agent did receive it, so the
/// report clears the pending restart, in the store and in memory, and the restart is not sent
/// again. A put-back the store refused and kept for retry is dropped by such a report, so no
/// retry queues it again. A status of another identifier changes nothing: the put-back restart
/// is sent next, and so is one after `UNSET`. A status that moves nothing ends it too, and a
/// clear the store refuses is answered all the same. Run on each store.
pub fn a_status_of_a_put_back_restart_clears_it(
    state: &AppState,
    failing: &std::sync::atomic::AtomicBool,
    stored: &dyn AgentStore,
) {
    use hivevm_opamp::proto::{CommandStatus, CommandStatuses, CommandType};
    crate::test_support::logged();
    let status = |id: &str, state: CommandStatuses| CommandStatus {
        command_id: uuid::Uuid::parse_str(id).expect("uuid").as_bytes().to_vec(),
        r#type: CommandType::Restart as i32,
        status: state as i32,
        error_message: String::new(),
    };
    let reporting = |uid: &InstanceUid, sequence_num, status: CommandStatus| {
        let mut msg = restartable(uid, sequence_num);
        msg.command_status = Some(status);
        state.process(msg, Transport::WebSocket, Some(1)).reply
    };
    let pending = |uid: &InstanceUid| {
        (
            queued(stored, uid),
            in_memory(state, uid, |record| record.restart_pending),
        )
    };
    for (byte, reported) in [
        (0x40, CommandStatuses::Executing),
        (0x41, CommandStatuses::Completed),
        (0x42, CommandStatuses::Failed),
        (0x43, CommandStatuses::Unsupported),
    ] {
        let uid = InstanceUid([byte; 16]);
        state.process(restartable(&uid, 1), Transport::WebSocket, Some(1));
        let Ok(id) = state.request_restart(&uid) else {
            panic!("queued")
        };
        let command = state.restart_command_for(&uid, 1).expect("sent");
        state.unsent(&command);
        assert_eq!(pending(&uid), (Some(true), Some(true)), "put back");

        let reply = reporting(&uid, 2, status(&id, reported));
        assert!(reply.command.is_none(), "{reported:?}: not sent again");
        assert_eq!(pending(&uid), (Some(false), Some(false)), "{reported:?}");
        assert!(
            state.restart_command_for(&uid, 1).is_none(),
            "{reported:?}: not sent again"
        );
    }

    let kept = InstanceUid([0x44; 16]);
    kept_put_back(state, failing, &kept);
    let id = in_memory(state, &kept, |record| record.last_command.clone())
        .flatten()
        .expect("a command")
        .id;
    assert!(kept_restarts(state).contains(&kept), "kept for retry");
    reporting(&kept, 2, status(&id, CommandStatuses::Executing));
    assert!(!kept_restarts(state).contains(&kept), "dropped");
    assert_eq!(state.retry_restarts(), 0, "nothing is kept");
    assert_eq!(
        pending(&kept),
        (Some(false), Some(false)),
        "not queued again"
    );

    let other = InstanceUid([0x45; 16]);
    state.process(restartable(&other, 1), Transport::WebSocket, Some(1));
    assert!(state.request_restart(&other).is_ok(), "queued");
    let command = state.restart_command_for(&other, 1).expect("sent");
    state.unsent(&command);
    let elsewhere = crate::domain::commands::LastCommand::queued(
        crate::domain::commands::CommandKind::Restart,
        1,
    );
    let reply = reporting(&other, 2, status(&elsewhere.id, CommandStatuses::Completed));
    assert!(
        reply.command.is_some(),
        "another identifier's status leaves the put-back restart to be sent"
    );

    let put_back = |uid: &InstanceUid| {
        state.process(restartable(uid, 1), Transport::WebSocket, Some(1));
        let Ok(id) = state.request_restart(uid) else {
            panic!("queued")
        };
        let command = state.restart_command_for(uid, 1).expect("sent");
        state.unsent(&command);
        id
    };

    // `UNSET` names no state, so it tells nothing: the put-back restart is sent.
    let unset = InstanceUid([0x46; 16]);
    let id = put_back(&unset);
    let reply = reporting(&unset, 2, status(&id, CommandStatuses::Unset));
    assert!(
        reply.command.is_some(),
        "UNSET leaves the restart to be sent"
    );

    // A status that does not move the command, as a repeat does, ends the put-back all the same.
    let repeated = InstanceUid([0x47; 16]);
    let id = put_back(&repeated);
    if let Some(command) = state
        .fleet
        .lock()
        .expect("fleet lock")
        .get_mut(&repeated)
        .and_then(|record| record.last_command.as_mut())
    {
        command.state = crate::domain::commands::CommandState::Executing;
    }
    let reply = reporting(&repeated, 2, status(&id, CommandStatuses::Executing));
    assert!(reply.command.is_none(), "a repeat: not sent again");
    assert_eq!(pending(&repeated), (Some(false), Some(false)), "a repeat");

    // A clear the store does not take is logged: the instance holds the restart as ended, and
    // the report is answered. What the store keeps differs by store: the file store writes the
    // record from memory on the report's own write, the database keeps the column.
    let refused = InstanceUid([0x48; 16]);
    let id = put_back(&refused);
    failing.store(true, Ordering::SeqCst);
    let reply = reporting(&refused, 2, status(&id, CommandStatuses::Completed));
    failing.store(false, Ordering::SeqCst);
    assert!(reply.command.is_none(), "not sent again");
    assert_eq!(
        in_memory(state, &refused, |record| record.restart_pending),
        Some(false),
        "held as ended"
    );
    assert_eq!(
        crate::test_support::lines_with(&["cannot clear a restart the agent received", &id]).len(),
        1,
        "a warning names the command"
    );
}

/// A restart taken whose send failed and whose put-back the store refused: kept for retry.
pub fn kept_put_back(state: &AppState, failing: &std::sync::atomic::AtomicBool, uid: &InstanceUid) {
    state.process(restartable(uid, 1), Transport::WebSocket, Some(1));
    assert!(state.request_restart(uid).is_ok(), "queued");
    let command = state.restart_command_for(uid, 1).expect("sent");
    failing.store(true, Ordering::SeqCst);
    state.unsent(&command);
    failing.store(false, Ordering::SeqCst);
}

/// A re-key an Agent asks for on the instance that holds it leaves nothing of it under the old
/// identity, on a shared store what was written of its presence included. The restart kept for
/// retry, tried again, is queued on the new identity.
pub fn a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity(
    state: &AppState,
    failing: &std::sync::atomic::AtomicBool,
    stored: &dyn AgentStore,
) {
    let old = InstanceUid([0x55; 16]);
    kept_put_back(state, failing, &old);
    let mut rekey = restartable(&old, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let new = state
        .process(rekey, Transport::WebSocket, Some(1))
        .uid
        .expect("carried");
    assert_ne!(new, old, "re-keyed");
    assert!(
        !state.holds_anything_of(&old),
        "nothing is left under the old identity"
    );
    assert_eq!(
        state.retry_restarts(),
        0,
        "the kept restart was tried and held"
    );
    assert_eq!(queued(stored, &new), Some(true), "on the new identity");
}

/// A forgotten Agent leaves nothing of it in what the instance holds, whatever was kept of it.
/// Before the forget it has a restart kept for retry, a re-key that failed and whose read back
/// failed too, so not known to have moved, the digest of its record, which a report written
/// since left, and on a shared store its presence written. Each part kept of it is shown to
/// keep something, so a part the setup misses fails here. `hooks` are the put-backs that fail,
/// the re-keys that fail and the read backs that fail of the [`Hooked`] store under `state`.
pub fn a_forgotten_agent_leaves_nothing_behind(
    state: &AppState,
    hooks: [&std::sync::atomic::AtomicBool; 3],
    shared: bool,
) {
    let [failing, refused, unreadable] = hooks;
    let uid = InstanceUid([0x54; 16]);
    kept_put_back(state, failing, &uid);
    refused.store(true, Ordering::SeqCst);
    unreadable.store(true, Ordering::SeqCst);
    let mut rekey = restartable(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = state.process(rekey, Transport::WebSocket, Some(1));
    refused.store(false, Ordering::SeqCst);
    assert_eq!(answered.uid, Some(uid), "not known: it keeps its identity");
    state.process(restartable(&uid, 3), Transport::WebSocket, Some(1));
    unreadable.store(false, Ordering::SeqCst);
    state.mark_disconnected(&[uid], 1);
    let mut parts = vec!["written", "unsure_rekeys", "unput_restarts"];
    if shared {
        parts.insert(1, "presence_written");
    }
    assert_eq!(state.kept.keeping(&uid), parts, "each part keeps something");
    assert!(state.forget_agent(&uid).is_ok(), "forgotten");
    assert!(
        !state.holds_anything_of(&uid),
        "nothing of the Agent is left"
    );
}

/// A kept put-back follows the re-key its Agent asks for: the retry queues the restart on the
/// new identity, and the Agent's next report under it is sent the restart. Run on each store.
pub fn a_kept_put_back_follows_a_rekey_the_agent_asks_for(
    state: &AppState,
    failing: &std::sync::atomic::AtomicBool,
    stored: &dyn AgentStore,
) {
    let uid = InstanceUid([0x3b; 16]);
    kept_put_back(state, failing, &uid);
    let mut rekey = restartable(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let new = state
        .process(rekey, Transport::WebSocket, Some(1))
        .uid
        .expect("carried");
    assert_ne!(new, uid, "re-keyed");
    assert_eq!(state.retry_restarts(), 0, "the retry held");
    assert_eq!(queued(stored, &uid), None, "the old row is gone");
    assert_eq!(
        queued(stored, &new),
        Some(true),
        "queued on the new identity"
    );
    let reply = state
        .process(restartable(&new, 3), Transport::WebSocket, Some(1))
        .reply;
    assert_eq!(
        reply.command.map(|c| c.r#type),
        Some(hivevm_opamp::proto::CommandType::Restart as i32),
        "the next report is sent it"
    );
}
