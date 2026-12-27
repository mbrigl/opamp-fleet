//! The Agent-record storage port (SRV-fleet-record-agents-hosts).
//!
//! The fleet is loaded whole at startup and held in memory; at runtime the store receives writes
//! and deletions for single Agents — `load`, `get`, `put`, `set_labels`, `set_restart_pending`,
//! `queue_restart`, `update_command`, `remove`, `rekey` — and one operation for a rollout, which
//! writes the revisions it pins and the assignments that pin them together
//! (SRV-state-stores-contract-pair §2). A report, a label change, a restart
//! request and a rollout each write their own part of a record, so on a store other Servers share
//! the write of one never undoes another's
//! (SRV-fleet-record-agents-hosts §2). The integrity questions a deletion
//! asks — is this pinned, which revisions are referenced — are queries of the port too, so an
//! adapter over a database answers them from its rows rather than the caller from a scan. The
//! port speaks the *typed* record: what bytes or rows a backend turns it into is the adapter's
//! own business.
//!
//! The write discipline (no write on a heartbeat, flush on graceful shutdown) deliberately lives
//! in the caller ([`crate::fleet::AppState`]), so no backend can get it wrong.
//!
//! Stored records are secret-bearing whatever the backend: a reported effective configuration is
//! whatever the Managed Process runs, credentials included. The filesystem adapter
//! ([`FsAgentStore`](crate::stores::fs::FsAgentStore)) answers with an owner-only directory; any
//! other adapter must answer with its own access control.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use hivevm_opamp::proto::{
    AgentDescription, AvailableComponents, ComponentHealth, ConnectionSettingsStatus,
    PackageStatuses, RemoteConfigStatus,
};
use hivevm_opamp::uid::InstanceUid;
use prost::Message;
use sha2::{Digest, Sha256};

use crate::domain::commands::LastCommand;
use crate::domain::configs::Pinned;
use crate::domain::listing::{AgentFilter, AgentSort, Candidate, Position};
use crate::domain::packages::PackageId;

/// What the derived values of `record` come from
/// (API-lists-paged-by-cursor §8).
#[must_use]
pub fn source_of<'a>(
    uid: &'a InstanceUid,
    record: &'a PersistedAgent,
) -> crate::domain::listing::Source<'a> {
    crate::domain::listing::Source {
        uid,
        description: record.description.as_ref(),
        health: record.health.as_ref(),
        remote_config_status: record.remote_config_status.as_ref(),
        package_statuses: record.package_statuses.as_ref(),
        capabilities: record.capabilities,
        transport: record.transport,
    }
}

/// Everything about one Agent that survives a restart: what it reported and what an operator
/// queued for it — never what a live connection knows (`connected`, the owning connection).
#[derive(Clone, Debug, PartialEq)]
pub struct PersistedAgent {
    pub sequence_num: u64,
    pub capabilities: u64,
    pub description: Option<AgentDescription>,
    pub health: Option<ComponentHealth>,
    pub effective_config: Option<String>,
    pub remote_config_status: Option<RemoteConfigStatus>,
    pub connection_settings_status: Option<ConnectionSettingsStatus>,
    pub package_statuses: Option<PackageStatuses>,
    pub available_components: Option<AvailableComponents>,
    /// The transport the last report arrived on — informational, never a routing key
    /// (CLT-modes-and-gateway-bounds).
    pub transport: Transport,
    pub last_seen_ms: u64,
    /// A queued restart is operator intent and survives like any other
    /// (SRV-fleet-record-agents-hosts).
    pub restart_pending: bool,
    /// What the operator's last rollout released to this Agent
    /// (SRV-deployments-and-pinned-rollouts §6): the Deployment, the Package pinned, and each
    /// Configuration's pinned revision. `None` — nothing has been rolled out.
    pub assignment: Option<crate::domain::agent_store::Assignment>,
    /// The operator's labels on this Agent (SRV-fleet-record-agents-hosts §21): part of its record,
    /// so they follow a re-key and leave with a forget.
    pub labels: BTreeMap<String, String>,
    /// The Host the Agent last arrived over (SRV-fleet-record-agents-hosts §16) — its own on a
    /// direct connection, the Gateway's behind one; `None` without `[client_ca]`. It grants
    /// nothing.
    pub host: Option<String>,
    /// The last command an operator gave this Agent and where it stands (opamp-spec v0.21.0).
    /// Written by [`AgentStore::queue_restart`] and [`AgentStore::update_command`]; on a store
    /// other Servers share, never by `put`. `None` — no command since it was recorded.
    pub last_command: Option<crate::domain::commands::LastCommand>,
}

impl PersistedAgent {
    /// A digest over the *durable* content — everything except `last_seen_ms` and `sequence_num`,
    /// which move on every report. This is what the caller's dirty check compares, so the common
    /// heartbeat, which changes nothing else, reaches no adapter at all
    /// (SRV-fleet-record-agents-hosts).
    ///
    /// It is computed from the record itself, never from an adapter's format
    /// (DEV-ports-and-adapters): each field length-prefixed so neighbours cannot run together, the
    /// wire-typed ones in their protobuf encoding. The digest lives in memory only, so its layout
    /// is free to change. The destructuring names every field, so a new one does not compile until
    /// it is placed here.
    pub fn durable_digest(&self) -> [u8; 32] {
        fn field(digest: &mut Sha256, bytes: &[u8]) {
            digest.update((bytes.len() as u64).to_le_bytes());
            digest.update(bytes);
        }
        fn message<M: Message>(digest: &mut Sha256, value: Option<&M>) {
            field(digest, &[u8::from(value.is_some())]);
            field(
                digest,
                &value.map(Message::encode_to_vec).unwrap_or_default(),
            );
        }
        let PersistedAgent {
            sequence_num: _,
            last_seen_ms: _,
            capabilities,
            description,
            health,
            effective_config,
            remote_config_status,
            connection_settings_status,
            package_statuses,
            available_components,
            transport,
            restart_pending,
            assignment,
            labels,
            host,
            // Written by its own two acts, never by a report's write, so no report moves it.
            last_command: _,
        } = self;
        let mut digest = Sha256::new();
        field(&mut digest, &capabilities.to_le_bytes());
        message(&mut digest, description.as_ref());
        message(&mut digest, health.as_ref());
        field(&mut digest, &[u8::from(effective_config.is_some())]);
        field(
            &mut digest,
            effective_config.as_deref().unwrap_or_default().as_bytes(),
        );
        message(&mut digest, remote_config_status.as_ref());
        message(&mut digest, connection_settings_status.as_ref());
        message(&mut digest, package_statuses.as_ref());
        message(&mut digest, available_components.as_ref());
        field(&mut digest, transport.as_str().as_bytes());
        field(&mut digest, &[u8::from(*restart_pending)]);
        field(&mut digest, &[u8::from(assignment.is_some())]);
        if let Some(assignment) = assignment {
            field(&mut digest, assignment.deployment.as_bytes());
            field(&mut digest, &[u8::from(assignment.package.is_some())]);
            if let Some(package) = &assignment.package {
                field(&mut digest, package.agent_type.as_bytes());
                field(&mut digest, package.version.as_bytes());
            }
            field(
                &mut digest,
                &(assignment.configurations.len() as u64).to_le_bytes(),
            );
            for (name, hash) in &assignment.configurations {
                field(&mut digest, name.as_bytes());
                field(&mut digest, hash.as_bytes());
            }
        }
        field(&mut digest, &(labels.len() as u64).to_le_bytes());
        for (key, value) in labels {
            field(&mut digest, key.as_bytes());
            field(&mut digest, value.as_bytes());
        }
        field(&mut digest, &[u8::from(host.is_some())]);
        field(&mut digest, host.as_deref().unwrap_or_default().as_bytes());
        digest.finalize().into()
    }
}

/// Where one Agent is connected, as the instance that carries it writes it
/// (SRV-fleet-record-agents-hosts §3 and §4): whether a connection carries
/// it, and when it was last heard from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Presence {
    pub connected: bool,
    pub last_seen_ms: u64,
}

/// One record as [`AgentStore::query`] reads it: the record, and whether its stored presence says
/// a connection carries the Agent (SRV-fleet-record-agents-hosts §3 and §6).
#[derive(Clone, Debug, PartialEq)]
pub struct StoredAgent {
    pub record: PersistedAgent,
    /// Connected as stored, and only while the instance it names as the holder has a live lease;
    /// `false` on a store that keeps no presence.
    pub connected: bool,
    /// The instance its presence names, while that instance has a live lease
    /// (SRV-instances-share-one-database §13);
    /// `None` on a store that keeps no presence.
    pub holder: Option<Holder>,
}

/// The instance that holds an Agent: the id of its lease, and the host name the lease records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    pub instance_id: String,
    pub host: String,
}

/// What [`AgentStore::query_page`] is asked
/// (API-lists-paged-by-cursor §9).
pub struct PageQuery<'a> {
    pub filter: &'a AgentFilter,
    pub sort: AgentSort,
    pub descending: bool,
    /// The position the page starts after; `None` for the first page.
    pub after: Option<&'a Position>,
    /// The most records it answers.
    pub limit: usize,
    /// A record heard from last before this is stale, where it promised heartbeats.
    pub seen_before_ms: u64,
}

/// One record of a page, with its presence and where its Client Agent places it
/// (SRV-fleet-record-agents-hosts §19), as the store found it.
#[derive(Clone, Debug, PartialEq)]
pub struct PagedAgent {
    pub uid: InstanceUid,
    pub stored: StoredAgent,
    /// Its Client Agent — itself, for the Client Agent — when its group holds exactly one.
    pub client_agent: Option<InstanceUid>,
    /// Its group holds more than one Client Agent.
    pub ambiguous: bool,
    /// The labels of its Client Agent; empty for the Client Agent itself.
    pub inherited: BTreeMap<String, String>,
    /// Where it stands in the order the page was sorted by, as the store sorted it: what the
    /// cursor of the page after it names.
    pub position: Position,
}

/// What [`AgentStore::reported_values`] answers
/// (API-lists-paged-by-cursor §9):
/// the distinct reported `key=value` pairs and `service_name` values, each sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReportedValues {
    pub pairs: Vec<String>,
    pub service_names: Vec<String>,
}

impl ReportedValues {
    /// The distinct values of `derived`, each sorted, at most `limit` of each.
    #[must_use]
    pub fn of<'a>(
        derived: impl IntoIterator<Item = &'a crate::domain::listing::Derived>,
        limit: usize,
    ) -> Self {
        let (mut pairs, mut names) = (BTreeSet::new(), BTreeSet::new());
        for derived in derived {
            pairs.extend(
                derived.reported.iter().filter_map(|(key, value)| {
                    value.as_ref().map(|value| format!("{key}={value}"))
                }),
            );
            if !derived.service_name.is_empty() {
                names.insert(derived.service_name.clone());
            }
        }
        ReportedValues {
            pairs: pairs.into_iter().take(limit).collect(),
            service_names: names.into_iter().take(limit).collect(),
        }
    }
}

/// What [`AgentStore::query_page`] answers: the page, and how many records match the filter.
#[derive(Debug, Default)]
pub struct AgentPage {
    pub agents: Vec<PagedAgent>,
    pub total: usize,
}

/// What [`AgentStore::take`] found of the holder it replaced
/// (SRV-instances-share-one-database §8).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Taken {
    /// The other instance the stored presence named as the holder, by the id of its lease; `None`
    /// where it named this instance or none.
    pub from: Option<String>,
    /// Whether this take is the one that made the holder change more than ten times within a
    /// minute: the Agent is likely a duplicate whose connections two instances take in turn.
    pub likely_duplicate: bool,
    /// The count of takes of the Agent, this one included: what a disconnect this instance writes
    /// must find still stored.
    pub take: u64,
}

/// What [`AgentStore::create_within`] did with the record of an Agent first heard of.
#[derive(Clone, Debug, PartialEq)]
pub enum Creation {
    /// It created the record.
    Created,
    /// A record was stored already, another Server's: this one, as it is stored.
    Found(Box<PersistedAgent>),
    /// The store holds the most records it may, and created none.
    Full,
}

/// What an assignment can pin (SRV-deployments-and-pinned-rollouts §12): what a deletion asks about
/// before it goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pin<'a> {
    /// A Configuration, at any of its revisions.
    Configuration(&'a str),
    /// A Package.
    Package(&'a PackageId),
    /// A Deployment, as the one a release went through.
    Deployment(&'a str),
}

impl Pin<'_> {
    /// Whether `assignment` pins it.
    #[must_use]
    pub fn pinned_by(&self, assignment: &Assignment) -> bool {
        match self {
            Pin::Configuration(name) => assignment.configurations.contains_key(*name),
            Pin::Package(id) => assignment.package.as_ref() == Some(*id),
            Pin::Deployment(name) => assignment.deployment == *name,
        }
    }
}

/// What [`AgentStore::remove_if_silent`] did with a record it found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Silenced {
    /// Removed; the Configurations its stored assignment named.
    Forgotten(Vec<String>),
    /// Still reporting, and kept.
    Reporting,
}

/// The storage port (SRV-fleet-record-agents-hosts, SRV-state-stores-contract-pair): the only thing
/// the fleet logic knows about persistence. A database or an external store is a new implementation
/// of these operations plus one wiring line — the rest of the Server is, by construction,
/// unaffected.
pub trait AgentStore: Send + Sync {
    /// Every persisted record, once, at startup. A record that cannot be read fails loudly — a
    /// fleet that silently lost members is worse than one that refuses to start
    /// (DEV-programs-run-on-tokio-axum).
    fn load(&self) -> Result<HashMap<InstanceUid, PersistedAgent>, String>;

    /// The record of `uid` as stored now, `None` when none is: what an instance reads again when
    /// another instance announced a change to it
    /// (SRV-instances-share-one-database §9).
    /// The default reads every record through [`load`](Self::load), as a store that
    /// is its only writer may; a shared store, and a wrapper of one, overrides it, or each read
    /// reads the whole fleet.
    ///
    /// # Errors
    /// Returns an error when the record cannot be read.
    fn get(&self, uid: &InstanceUid) -> Result<Option<PersistedAgent>, String> {
        Ok(self.load()?.remove(uid))
    }

    /// The records of `uids` as stored now, in one read, none for a uid with no record: what an
    /// instance reads again under its fleet lock, where one read per record would hold the lock
    /// for as many round trips. The default reads every record through [`load`](Self::load), as a
    /// store that is its only writer may; a shared store, and a wrapper of one, overrides it, or
    /// the read under the fleet lock reads the whole fleet.
    ///
    /// # Errors
    /// Returns an error when the records cannot be read.
    fn get_many(
        &self,
        uids: &[InstanceUid],
    ) -> Result<HashMap<InstanceUid, PersistedAgent>, String> {
        let mut all = self.load()?;
        Ok(uids
            .iter()
            .filter_map(|uid| all.remove_entry(uid))
            .collect())
    }

    /// Every stored record with its presence, or those of `only` where it names some, in the order
    /// of their `instance_uid`: what the Operator plane reads where the fleet is not in memory
    /// (SRV-state-stores-contract-pair §3). The default reads every record
    /// through [`load`](Self::load), each disconnected, as a store that keeps no presence may; a
    /// shared store, and a wrapper of one, overrides it.
    ///
    /// # Errors
    /// Returns an error when the records cannot be read.
    fn query(
        &self,
        only: Option<&[InstanceUid]>,
    ) -> Result<Vec<(InstanceUid, StoredAgent)>, String> {
        let mut all: Vec<(InstanceUid, StoredAgent)> = self
            .load()?
            .into_iter()
            .filter(|(uid, _)| only.is_none_or(|only| only.contains(uid)))
            .map(|(uid, record)| {
                (
                    uid,
                    StoredAgent {
                        record,
                        connected: false,
                        holder: None,
                    },
                )
            })
            .collect();
        all.sort_by_key(|(uid, _)| uid.0);
        Ok(all)
    }

    /// The records that match `query.filter`, with their presence, in the order of its sort after
    /// the position it names, at most `query.limit` of them, and the number that match
    /// (API-lists-paged-by-cursor §9).
    /// The default answers from every record [`load`](Self::load) reads, each
    /// disconnected and held by none, as a store that keeps no presence may. It knows no host
    /// register, so it places no Agent under a Client Agent and matches no Host value: a Server
    /// on such a store answers the Operator plane's lists from memory, and asks this only for the
    /// Agents that arrived over a Host. A shared store, and a wrapper of one, overrides it.
    ///
    /// # Errors
    /// Returns an error when the records cannot be read.
    fn query_page(&self, query: &PageQuery<'_>) -> Result<AgentPage, String> {
        let none = BTreeMap::new();
        let mut matching = Vec::new();
        for (uid, record) in self.load()? {
            let derived = crate::domain::listing::derive(&source_of(&uid, &record));
            let effective =
                crate::domain::labels::effective_description(&crate::domain::labels::Sources {
                    host: &none,
                    reported: record.description.as_ref(),
                    own: &record.labels,
                    inherited: &none,
                });
            let candidate = Candidate {
                derived: &derived,
                connected: false,
                stale: crate::domain::listing::is_stale(
                    record.capabilities,
                    record.last_seen_ms,
                    query.seen_before_ms,
                ),
                holder: None,
                host: record.host.as_deref(),
                effective: effective.as_ref(),
                own: &record.labels,
                inherited: &none,
                host_values: &none,
            };
            if !query.filter.admits(&candidate) {
                continue;
            }
            let position = Position {
                key: crate::domain::listing::agent_key(
                    query.sort,
                    &derived,
                    false,
                    record.sequence_num,
                    record.last_seen_ms,
                ),
                tiebreak: uid.to_string(),
            };
            matching.push((
                position.clone(),
                PagedAgent {
                    uid,
                    stored: StoredAgent {
                        record,
                        connected: false,
                        holder: None,
                    },
                    client_agent: None,
                    ambiguous: false,
                    inherited: BTreeMap::new(),
                    position,
                },
            ));
        }
        let page =
            crate::domain::listing::page(matching, query.descending, query.after, query.limit);
        Ok(AgentPage {
            agents: page.entries,
            total: page.total,
        })
    }

    /// The distinct reported `key=value` pairs and `service_name` values of every record, each
    /// sorted, at most `limit` of each: what the UI suggests
    /// (API-lists-paged-by-cursor §9).
    /// The default answers from every record [`load`](Self::load) reads; a shared store,
    /// and a wrapper of one, overrides it.
    ///
    /// # Errors
    /// Returns an error when the records cannot be read.
    fn reported_values(&self, limit: usize) -> Result<ReportedValues, String> {
        let derived: Vec<crate::domain::listing::Derived> = self
            .load()?
            .iter()
            .map(|(uid, record)| crate::domain::listing::derive(&source_of(uid, record)))
            .collect();
        Ok(ReportedValues::of(&derived, limit))
    }

    /// Whether other Servers write this store too, so the fleet reads an Agent it does not hold
    /// from it rather than from what it loaded, and decides an act on an Agent from what it stores
    /// (SRV-state-stores-contract-pair §3). A store that is its one Server's alone
    /// says no.
    fn is_shared(&self) -> bool {
        false
    }

    /// Creates one record, or replaces the part of it a report decides: what the Agent reported,
    /// the transport, `last_seen_ms` and the Host it arrived over. The labels, the assignment and
    /// `restart_pending` of a record that exists stay as they are stored, since the acts that
    /// decide them write them (SRV-fleet-record-agents-hosts §2). A store
    /// whose one Server is its only writer may write the whole record, which that Server holds.
    fn put(&self, uid: &InstanceUid, record: &PersistedAgent) -> Result<(), String>;

    /// Writes the part of a stored record a report decides, as [`put`](Self::put) does of one that
    /// exists, and creates none: what the fleet writes of an Agent whose record it created or read.
    /// Answers whether there was a record. On a shared store none means another Server forgot the
    /// Agent, and writing it again would undo that and pass the bound of
    /// [`create_within`](Self::create_within) (SRV-fleet-record-agents-hosts §14). A store whose
    /// one Server is its only writer writes the record whole.
    ///
    /// A shared store announces a write that makes the record a Client Agent behind a Gateway's
    /// Host, which the stored record was not, named by the Host, right after the write commits, so
    /// every other Server places the Gateway's groups again
    /// (SRV-instances-share-one-database §8 and §9).
    /// A store whose one Server is its only writer has no one to tell.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn write_report(&self, uid: &InstanceUid, record: &PersistedAgent) -> Result<bool, String> {
        self.put(uid, record)?;
        Ok(true)
    }

    /// [`write_report`](Self::write_report) at the shutdown flush: on a shared store only where
    /// the stored holder is `holder`, or is none and the stored count of takes is still `take`,
    /// the count this Server was last answered for the Agent, so an Agent that moved to another
    /// Server keeps what that Server wrote of it, also once it disconnected there, however the
    /// Servers' clocks differ (SRV-fleet-record-agents-hosts §2), and only where the stored
    /// sequence number is not higher than the record's, so a Server that still holds the row as it
    /// stops leaves a newer report another Server wrote meanwhile
    /// (SRV-instances-share-one-database §8).
    /// `holder`
    /// is the instance id of this Server's lease, `None` without one, and `take` is `None` where
    /// this Server was answered none. Answers whether it wrote the record. A store whose one
    /// Server is its only writer writes as `write_report` does.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn write_report_unless_held_elsewhere(
        &self,
        uid: &InstanceUid,
        record: &PersistedAgent,
        holder: Option<&str>,
        take: Option<u64>,
    ) -> Result<bool, String> {
        let _ = (holder, take);
        self.write_report(uid, record)
    }

    /// Creates the record of an Agent first heard of, unless the store holds `max_records` records
    /// already. A shared store counts them where they are stored, in the step that creates it, so
    /// the bound holds for every Server on it, however many create at once
    /// (SEC-admission-bootstrap-ca-optional §12). A record stored already is answered as it is
    /// stored, written nothing, and passes no bound. A store whose one Server holds every record
    /// bounds them in memory, and creates it.
    ///
    /// # Errors
    /// Returns an error when the records cannot be counted, or the record read or written.
    fn create_within(
        &self,
        uid: &InstanceUid,
        record: &PersistedAgent,
        max_records: usize,
    ) -> Result<Creation, String> {
        let _ = max_records;
        self.put(uid, record)?;
        Ok(Creation::Created)
    }

    /// Sets the labels of one record and nothing else, and announces it to the other Servers on the
    /// store. Answers whether there was a record to set them on.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn set_labels(
        &self,
        uid: &InstanceUid,
        labels: &BTreeMap<String, String>,
    ) -> Result<bool, String>;

    /// Sets or clears the queued restart of one record and nothing else, and announces a request
    /// to the other Servers on the store. Answers what it was before, `None` when there is no
    /// record: the Server that delivers a restart clears it first and delivers it only when it was
    /// still queued, so a request another Server set after that clear stays queued, and one another
    /// Server delivered already is not delivered twice.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn set_restart_pending(&self, uid: &InstanceUid, pending: bool)
        -> Result<Option<bool>, String>;

    /// Queues a restart of one record in one step: makes `command` its last command, whatever
    /// command it held, since an operator's request replaces the one before, and sets
    /// `restart_pending`, and announces the request to the other Servers on the store. It writes
    /// nothing else. Answers whether there was a record. Both are written or neither, so no
    /// command is left queued whose restart is never delivered, and no other Server reads one
    /// without the other (SRV-state-stores-contract-pair §2).
    ///
    /// # Errors
    /// Returns an error when the record cannot be written; nothing is then written.
    fn queue_restart(&self, uid: &InstanceUid, command: &LastCommand) -> Result<bool, String>;

    /// Clears the queued restart of one record only while its last command is the one of
    /// `command_id`: what a status the Agent reported of that command does, since it tells the
    /// Agent received it, so a restart put back after a send seen to fail is not delivered twice.
    /// A request made meanwhile, through this Server or another, carries another identifier and
    /// stays queued. It writes nothing else and announces nothing. Answers whether it cleared one.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn clear_restart_of(&self, uid: &InstanceUid, command_id: &str) -> Result<bool, String>;

    /// Writes where `command` stands, only while the record's last command is the one of its
    /// identifier and has not ended: a status taken up of a command that another Server replaced
    /// meanwhile, or ended, writes nothing, so its end is written, and audited, once. It writes
    /// nothing else. Answers whether it wrote.
    ///
    /// # Errors
    /// Returns an error when the record cannot be written.
    fn update_command(&self, uid: &InstanceUid, command: &LastCommand) -> Result<bool, String>;

    /// Forgets one record (SRV-fleet-record-agents-hosts); removing what is already absent is not
    /// an error.
    fn remove(&self, uid: &InstanceUid) -> Result<(), String>;

    /// Writes the presence of the Agents `holder` carries, one batch, in the order of their
    /// `instance_uid` whatever order they are given in, so two batches over the same Agents never
    /// deadlock (SRV-fleet-record-agents-hosts §4). Each Agent comes with
    /// the count of takes `holder` was last answered for it, `None` where it was answered none. A
    /// connected Agent names `holder` as the instance that holds its connection where the stored
    /// presence names `holder`, and anew only where it names none or an instance without a live
    /// lease, and, where the Agent comes with a count, only while the stored count is still that
    /// one: a batch read before another instance took the Agent never undoes that take, and writes
    /// nothing of it. Naming `holder` anew counts as a take. A disconnect is written only of an
    /// Agent whose stored presence names `holder` and still holds the count it comes with, so it
    /// never undoes another instance's take, nor a take of `holder` made since, however the
    /// instances' clocks differ; `last_seen_ms` never moves back. A record no longer stored is
    /// written nothing. Answers the count of takes of each connected Agent it wrote. A store whose
    /// one Server holds every presence in memory keeps none, writes nothing, and answers none.
    ///
    /// # Errors
    /// Returns an error when the batch cannot be written; nothing of it is then written.
    fn write_presence(
        &self,
        holder: &str,
        presence: &[(InstanceUid, Presence, Option<u64>)],
    ) -> Result<HashMap<InstanceUid, u64>, String> {
        let _ = (holder, presence);
        Ok(HashMap::new())
    }

    /// Takes an Agent whose connection `holder` now carries, outside the batches: one conditional
    /// step that names `holder` as the instance that holds its connection, writes it connected and
    /// last heard from at `last_seen_ms`, which never moves back, counts the take, and answers the
    /// count and the holder it replaced. A shared store announces the take to the other Servers
    /// when the holder it replaced is another Server, live lease or not, so that one stops carrying
    /// it, and counts each change of holder, so the take that makes it change more than ten times
    /// within a minute says so
    /// (SRV-instances-share-one-database §8).
    /// Answers `None` when there is no record. A store whose one Server holds every
    /// presence in memory keeps none, and writes nothing.
    ///
    /// # Errors
    /// Returns an error when the record cannot be read or written; nothing is then written.
    fn take(
        &self,
        uid: &InstanceUid,
        holder: &str,
        last_seen_ms: u64,
    ) -> Result<Option<Taken>, String> {
        let _ = (uid, holder, last_seen_ms);
        Ok(Some(Taken::default()))
    }

    /// The holder each stored presence of `uids` names, by the id of its lease, `None` where it
    /// names none; a record not stored is left out. What an instance that heard of a take reads
    /// to decide whether it still carries the Agent
    /// (SRV-instances-share-one-database §8).
    ///
    /// # Errors
    /// Returns an error when the records cannot be read, and on a store that keeps no presence.
    fn holders(
        &self,
        uids: &[InstanceUid],
    ) -> Result<HashMap<InstanceUid, Option<String>>, String> {
        let _ = uids;
        Err("this store keeps no presence; its Server decides from what it holds".to_string())
    }

    /// The holder each stored presence of `uids` names, as [`holders`](Self::holders) answers it,
    /// and the record's count of takes; a record not stored is left out. What an instance that does
    /// not know whether its take was written, since its answer was lost, reads before it writes the
    /// Agent's disconnect under the count it read. A database adapter reads them under a share
    /// lock, which waits for a take still in flight
    /// (SRV-instances-share-one-database §8).
    ///
    /// # Errors
    /// Returns an error when the records cannot be read, and on a store that keeps no presence.
    fn takes(
        &self,
        uids: &[InstanceUid],
    ) -> Result<HashMap<InstanceUid, (Option<String>, u64)>, String> {
        let _ = uids;
        Err("this store keeps no presence; its Server decides from what it holds".to_string())
    }

    /// Forgets one record of a shared store when its stored presence lets it go: when no instance
    /// with a live lease holds its connection, or it was last heard from before `silent_before_ms`
    /// (SRV-fleet-record-agents-hosts §11). The presence is read and the
    /// record removed in one step, so no report written meanwhile is forgotten unseen. Answers
    /// `None` when there is no record, and otherwise whether it was forgotten, with the
    /// Configurations its stored assignment named, read in the same step: what the forget collects
    /// the revisions of, whatever another instance released meanwhile.
    ///
    /// # Errors
    /// Returns an error when the record cannot be read or removed, and on a store that keeps no
    /// presence, whose one Server decides from what it holds.
    fn remove_if_silent(
        &self,
        uid: &InstanceUid,
        silent_before_ms: u64,
    ) -> Result<Option<Silenced>, String> {
        let _ = (uid, silent_before_ms);
        Err("this store keeps no presence; its Server decides from what it holds".to_string())
    }

    /// The identity reassignment (`RequestInstanceUid`): one operation, so an adapter with atomic
    /// rename or transactions can make it one step. A shared store moves the record as it is
    /// stored and writes nothing of `record`, so what another Server set stays, moves nothing of
    /// a record it no longer holds, and announces the old identity forgotten, so another Server
    /// holding it drops it.
    ///
    /// # Errors
    /// Returns an error when the record cannot be moved; it then stays under `old`.
    fn rekey(
        &self,
        old: &InstanceUid,
        new: &InstanceUid,
        record: &PersistedAgent,
    ) -> Result<(), String> {
        self.put(new, record)?;
        self.remove(old)
    }

    /// Whether a [`rekey`](Self::rekey) of `old` to `new` that answered an error was made all the
    /// same: the record is stored under `new` and no longer under `old`. What an instance whose
    /// re-key lost its answer reads back before it answers the Agent; a database adapter waits for
    /// a move of the record still in flight
    /// (SRV-instances-share-one-database §10).
    ///
    /// # Errors
    /// Returns an error when the records cannot be read; the outcome is then not known.
    fn moved(&self, old: &InstanceUid, new: &InstanceUid) -> Result<bool, String> {
        Ok(self.get(new)?.is_some() && self.get(old)?.is_none())
    }

    /// A rollout (SRV-state-stores-contract-pair §2): the revisions it pins, each added to its
    /// Configuration's retained revisions by its hash and no other revision touched, and the
    /// records carrying the assignments that pin them, as one operation. A database adapter holds
    /// each pinned Configuration's row against a collection until it commits, so no other instance
    /// collects a revision it pins
    /// ([`ConfigBackend::collect`](crate::domain::configs::ConfigBackend::collect)). An adapter
    /// that cannot make it one step writes the revisions first, so a failure part-way leaves at
    /// most a revision nothing references — which the next load collects — and never an assignment
    /// pinning a revision that was not written. A record that cannot be written leaves the records
    /// as they were: an adapter that writes them one by one puts back the ones it already wrote,
    /// and what [`pinning`](Self::pinning) and [`referenced_revisions`](Self::referenced_revisions)
    /// answer follows what it stores. Of each record a shared store writes the assignment alone,
    /// and of a record it no longer holds nothing; it writes them in the order of their
    /// `instance_uid` whatever order they are given in, so two releases over the same Agents on two
    /// Servers wait for each other and never deadlock. Answers the Agents whose records it wrote,
    /// in the order given: on a shared store not one forgotten through another Server, whose
    /// assignment a rollout therefore neither counts nor holds.
    ///
    /// # Errors
    /// Returns an error when the revisions or a record cannot be written.
    fn release(
        &self,
        revisions: &[Pinned],
        agents: &[(InstanceUid, PersistedAgent)],
    ) -> Result<Vec<InstanceUid>, String>;

    /// How many stored assignments pin `pin` (SRV-deployments-and-pinned-rollouts §12).
    fn pinning(&self, pin: Pin<'_>) -> usize;

    /// The revision hashes of the Configuration `name` that stored assignments reference — what
    /// its retained revisions are collected down to (SRV-deployments-and-pinned-rollouts).
    fn referenced_revisions(&self, name: &str) -> BTreeSet<String>;
}

#[cfg(any(test, feature = "testing"))]
#[cfg_attr(not(test), allow(dead_code, unused_imports))]
pub mod tests {
    use super::*;

    pub fn record() -> PersistedAgent {
        PersistedAgent {
            sequence_num: 7,
            capabilities: hivevm_opamp::proto::AgentCapabilities::ReportsStatus as u64,
            description: Some(AgentDescription {
                identifying_attributes: vec![hivevm_opamp::attributes::string_attr(
                    "service.name",
                    "otelcol",
                )],
                ..Default::default()
            }),
            health: Some(ComponentHealth {
                healthy: true,
                ..Default::default()
            }),
            effective_config: Some("receivers: {}".to_string()),
            remote_config_status: Some(RemoteConfigStatus {
                last_remote_config_hash: vec![1, 2, 3],
                ..Default::default()
            }),
            connection_settings_status: None,
            package_statuses: None,
            available_components: None,
            transport: Transport::WebSocket,
            last_seen_ms: 123,
            restart_pending: true,
            last_command: None,
            assignment: Some(crate::domain::agent_store::Assignment {
                deployment: "stable".to_string(),
                package: Some(PackageId::new("otelcol", "1.2.3").expect("package id")),
                configurations: BTreeMap::from([("base".to_string(), "0123abcd".repeat(8))]),
                removal: None,
            }),
            labels: BTreeMap::from([("rollout".to_string(), "canary".to_string())]),
            host: Some("0192f0c4-host".to_string()),
        }
    }

    /// The dirty check's foundation: a report that only moves the timestamp and the sequence
    /// number — a heartbeat — has the same durable digest, so the caller writes nothing.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_heartbeat_does_not_change_the_durable_digest() {
        let settled = record();
        let mut beaten = record();
        beaten.last_seen_ms += 30_000;
        beaten.sequence_num += 1;
        assert_eq!(settled.durable_digest(), beaten.durable_digest());

        let mut changed = record();
        changed.health = Some(ComponentHealth {
            healthy: false,
            ..Default::default()
        });
        assert_ne!(settled.durable_digest(), changed.durable_digest());
    }

    /// Every durable field reaches the digest, and an absent value is not an empty one: a change
    /// the digest missed would never be written.
    #[test]
    fn every_durable_change_moves_the_digest() {
        let settled = record().durable_digest();
        let changes: [fn(&mut PersistedAgent); 12] = [
            |r| r.capabilities ^= 1,
            |r| r.effective_config = Some("x: 1".into()),
            |r| r.transport = Transport::Http,
            |r| r.restart_pending = !r.restart_pending,
            |r| r.assignment = None,
            |r| r.labels.clear(),
            |r| {
                r.labels.insert("rollout".into(), "stable".into());
            },
            |r| r.host = None,
            |r| {
                if let Some(a) = r.assignment.as_mut() {
                    a.configurations.insert("a".into(), "1".into());
                }
            },
            |r| {
                if let Some(a) = r.assignment.as_mut() {
                    a.package = None;
                }
            },
            |r| {
                if let Some(a) = r.assignment.as_mut() {
                    a.deployment = "d".into();
                }
            },
            |r| {
                if let Some(a) = r.assignment.as_mut() {
                    a.package = Some(PackageId {
                        agent_type: "t".into(),
                        version: "1".into(),
                    });
                }
            },
        ];
        for (i, change) in changes.iter().enumerate() {
            let mut changed = record();
            change(&mut changed);
            assert_ne!(
                changed.durable_digest(),
                settled,
                "change {i} left the digest"
            );
        }
    }
}

/// Which transport a report arrived on. Recorded for the operator; it never keys any state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Http,
    WebSocket,
}
impl Transport {
    pub fn as_str(self) -> &'static str {
        match self {
            Transport::Http => "http",
            Transport::WebSocket => "websocket",
        }
    }

    /// The inverse of [`as_str`](Self::as_str). Anything but `websocket` reads as HTTP: the
    /// transport is recorded for the operator and keys nothing, so an unknown spelling is not
    /// worth refusing a stored record over.
    pub fn parse(text: &str) -> Self {
        match text {
            "websocket" => Transport::WebSocket,
            _ => Transport::Http,
        }
    }
}

/// One Agent's assignment (SRV-deployments-and-pinned-rollouts §6): one release, pinned as of the
/// press that wrote it and replaced whole by the next.
///
/// The Deployment is carried alongside the release rather than derived from it, because a
/// Deployment re-aimed or edited after the act must not change what an Agent was given, nor what
/// the fleet view says it was given through. The signature a package offer travels with is the
/// entry's own (PKG-signed-packages-and-delivery).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assignment {
    /// The Deployment the release went through.
    pub deployment: String,
    /// The Package pinned, if any — at most one, because an Agent belongs to at most one
    /// Deployment and a Deployment holds one Package per Agent type. The Baseline's "one top-level
    /// package" is structural here rather than enforced by a rule at the write.
    pub package: Option<PackageId>,
    /// Every Configuration released: its name → the content hash of the revision released, one
    /// of the `ConfigStore`'s retained revisions.
    pub configurations: BTreeMap<String, String>,
    /// The Agent type whose Package the press removes, where the Deployment marked it for removal
    /// and holds no Package for it (PKG-uninstall-explicit-until-put-back §4): the Agent is offered
    /// a set without the package (§5). Never beside a [`package`](Self::package).
    pub removal: Option<String>,
}
impl Assignment {
    /// Whether a stored assignment keeps the rules its write met, which both stores ask on load
    /// (SRV-state-stores-contract-pair §4): the Deployment's and each Configuration's name keep the
    /// name grammar of [`validate_name`](crate::domain::configs::validate_name), and each pinned
    /// revision is named by a content hash, the form
    /// [`revision_hash`](crate::domain::configs::revision_hash) gives. Whether the revision is
    /// still retained is not asked. Each store names the record before the message.
    ///
    /// # Errors
    /// Returns the rule the assignment breaks.
    pub fn check(&self) -> Result<(), String> {
        if let Some(agent_type) = &self.removal {
            crate::domain::packages::validate_identity_token(agent_type, "agent type")
                .map_err(|e| format!("the assignment's removal {agent_type:?}: {e}"))?;
            if self.package.is_some() {
                return Err(format!(
                    "the assignment removes {agent_type:?} beside the package it pins"
                ));
            }
        }
        let deployment = &self.deployment;
        crate::domain::configs::validate_name(deployment)
            .map_err(|e| format!("the assignment's deployment {deployment:?}: {e}"))?;
        for (name, revision) in &self.configurations {
            crate::domain::configs::validate_name(name)
                .map_err(|e| format!("the assignment's configuration {name:?}: {e}"))?;
            if !crate::domain::blobs::is_hash(revision) {
                return Err(format!(
                    "the assignment's configuration {name:?}: revision {revision:?} is no content \
                     hash, 64 lowercase hexadecimal digits"
                ));
            }
        }
        Ok(())
    }
}
