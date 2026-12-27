//! What the Server signed, and what it no longer trusts (SEC-admission-bootstrap-ca-optional).
//!
//! The **register** holds every certificate the client CA signed, with the certificate it renewed
//! as its predecessor, so a revocation reaches every renewal made after the certificate it names.
//! An entry stays while it, or a certificate descended from it, is still valid. The **list** holds
//! revoked certificates, by the CA that issued them and serial. Both persist through a
//! [`LedgerStore`]; a change is written before it is answered, and every revocation is announced,
//! so an open session can end the moment the certificate that admitted it is revoked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use crate::domain::time::Clock;

/// The revocations one list holds at most (SRV-state-stores-contract-pair §10).
pub const MAX_REVOCATIONS: usize = 100_000;

/// The certificates the register holds at most (SRV-state-stores-contract-pair §9).
pub const MAX_ISSUED: usize = 100_000;

/// The reads of a reload swapped in no more, as an act of this instance's own committed while
/// each ran, before the reload reads the store under the state lock
/// ([`Revocations::reload_ledger`]).
pub const RELOAD_SWAPS_REFUSED: usize = 3;

/// The certificates the register holds at most in one chain — below one root, the first
/// certificate a chain renews from: enough for a Gateway's downstream Agents, few enough that one
/// member cannot fill the register (SRV-state-stores-contract-pair §9).
pub const MAX_DESCENDANTS_PER_ROOT: usize = 10_000;

/// The room the register keeps for enrolments: a renewal is refused once fewer are left, so
/// renewals alone cannot shut out a new host (SRV-state-stores-contract-pair §9).
pub const ENROLMENT_RESERVE: usize = 1_000;

/// A certificate by its issuer and serial: the issuer as the SHA-256 of its DER-encoded name, hex,
/// so no text form of a name can fail to match; the serial as lowercase hex without separators or
/// leading zeros.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CertId {
    pub issuer: String,
    pub serial: String,
}

impl CertId {
    #[must_use]
    pub fn new(issuer_der: &[u8], serial: &str) -> Self {
        CertId {
            issuer: name_hash(issuer_der),
            serial: normalize_serial(serial),
        }
    }
}

use hivevm_pki::{name_hash, normalize_serial, MAX_SERIAL_HEX};

/// A CA whose certificates can be revoked: the client CA or the bootstrap CA
/// (SEC-admission-bootstrap-ca-optional §27).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Authority {
    /// `client` or `bootstrap` — what an operator names.
    pub role: String,
    /// The SHA-256 of its DER-encoded subject, hex.
    pub subject: String,
    /// Its subject as text, for the operator to read.
    pub name: String,
}

/// What a signed certificate says about itself — what the signer reports back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Facts {
    pub id: CertId,
    /// The issuer's name as text, for the operator to read.
    pub issuer_name: String,
    pub subject: String,
    /// SHA-256 of the certified public key, hex.
    pub key_fingerprint: String,
    /// Milliseconds since the Unix epoch.
    pub not_after_ms: u64,
    /// The host the certificate was issued to (SEC-enrolment-bootstrap-or-token §17) — the stable
    /// identity a host keeps across renewals and re-keys; `None` for a certificate an operator
    /// provisioned.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// The values of its subject a Host carries (SRV-fleet-record-agents-hosts §15); empty when it
    /// has none.
    #[serde(default, skip_serializing_if = "SubjectValues::is_empty")]
    pub subject_values: SubjectValues,
}

/// The values of a client certificate's subject a Host carries into the effective description of
/// the Agents that arrive over it directly (SRV-fleet-record-agents-hosts §15 and §18). Each holds
/// the first value of its attribute in the subject; empty when the subject has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectValues {
    /// `C`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country: String,
    /// `ST`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    /// `L`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locality: String,
    /// `O`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub organization: String,
    /// `OU`, which the description calls the site.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub organizational_unit: String,
    /// `organizationIdentifier` (2.5.4.97).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub organization_identifier: String,
}

impl SubjectValues {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.attributes().next().is_none()
    }

    /// The `fleet.host.*` attributes these values are (SRV-fleet-record-agents-hosts §18), the
    /// empty ones left out.
    pub fn attributes(&self) -> impl Iterator<Item = (&'static str, &str)> {
        [
            ("fleet.host.country", self.country.as_str()),
            ("fleet.host.state", self.state.as_str()),
            ("fleet.host.locality", self.locality.as_str()),
            ("fleet.host.organization", self.organization.as_str()),
            ("fleet.host.site", self.organizational_unit.as_str()),
            (
                "fleet.host.organization_id",
                self.organization_identifier.as_str(),
            ),
        ]
        .into_iter()
        .filter(|(_, value)| !value.is_empty())
    }
}

/// The certificate a connection presented: what it renews, and the host it speaks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presented {
    pub id: CertId,
    pub host: Option<String>,
    /// Its subject's values, which a Host made at its first report carries
    /// (SRV-fleet-record-agents-hosts §15).
    pub subject_values: SubjectValues,
    /// Its `not_after`: every admission moves its Host's valid until forward to it
    /// (SRV-fleet-record-agents-hosts §15).
    pub not_after_ms: u64,
    /// The SHA-256 of its public key, which a renewal of it must match in the register
    /// (SEC-post-quantum-hybrid §43).
    pub key_fingerprint: String,
}

/// A Host: what a client certificate's host id names (SEC-enrolment-bootstrap-or-token §17,
/// SRV-fleet-record-agents-hosts §15).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    /// A Gateway carries other hosts' Agents, so its certificate binds none of them.
    #[serde(default)]
    pub gateway: bool,
    /// The `instance_uid`s that have reported with this host's certificate, hex.
    #[serde(default)]
    pub instance_uids: BTreeSet<String>,
    /// The subject values of the client certificate it was issued, or — for a Host made at its
    /// first report — of the certificate it presented.
    #[serde(default, skip_serializing_if = "SubjectValues::is_empty")]
    pub subject: SubjectValues,
    /// When its enrolment was approved, in milliseconds since the Unix epoch; `None` for a Host a
    /// provisioned certificate made at its first report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approved_ms: Option<u64>,
    /// The latest `not_after` of a certificate naming it that the Server issued or that it
    /// presented, in milliseconds since the Unix epoch (SRV-fleet-record-agents-hosts §15). Every
    /// issuance and every admission moves it forward, never back. Once it has passed, a Host not
    /// marked as a Gateway ends with its bindings. `None` for a Host written before it had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub valid_until_ms: Option<u64>,
}

impl Host {
    /// Moves its valid until forward to `not_after_ms`, never back; answers whether it moved.
    fn extend(&mut self, not_after_ms: u64) -> bool {
        if self.valid_until_ms >= Some(not_after_ms) {
            return false;
        }
        self.valid_until_ms = Some(not_after_ms);
        true
    }
}

/// The Agents a host's certificate speaks for (SRV-fleet-record-agents-hosts §16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeaksFor {
    /// A host marked as a Gateway: it carries other hosts' Agents, and the Server keeps no record
    /// of which.
    Any,
    /// The `instance_uid`s bound to the host, hex.
    Agents(BTreeSet<String>),
}

/// A version of the hosts, numbered so no older one is written over a newer.
type HostsVersion = (u64, BTreeMap<String, Host>);

/// The certificates one host may hold at once (SEC-enrolment-bootstrap-or-token §17): the one in
/// force, its renewal, and one more for a renewal whose answer was lost.
pub const MAX_PER_HOST: usize = 3;

/// The `instance_uid`s one host may speak for: a Client carries an Agent per Supervisor.
pub const MAX_UIDS_PER_HOST: usize = 256;

/// A certificate the client CA signed, PEM, and what it says about itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signed {
    pub pem: String,
    pub facts: Facts,
}

/// The register entry of a certificate an approval signed and the Host it mints, prepared and not
/// yet written: written with the decision on its request, and taken up in memory once that decision
/// is written (SRV-state-stores-contract-pair §9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approved {
    pub(crate) issued: Issued,
    pub bounds: RegisterBounds,
    pub(crate) mint: Option<(String, Host)>,
    /// The bootstrap certificate the request came with; `None` for a request by token.
    pub bootstrap: Option<CertId>,
}

impl Approved {
    /// The entry it registers.
    #[must_use]
    pub fn issued(&self) -> &Issued {
        &self.issued
    }

    /// The Host it mints, as its row is written when the store has none.
    pub fn mint(&self) -> Option<(&str, &Host)> {
        self.mint
            .as_ref()
            .map(|(host, entry)| (host.as_str(), entry))
    }
}

/// What a register write that is not [`Registered::Registered`] is refused with.
pub fn refusal(registered: Registered) -> Result<(), String> {
    match registered {
        Registered::Registered => Ok(()),
        Registered::Full(why) => Err(why),
        Registered::Revoked => Err(RENEWS_REVOKED.to_string()),
        Registered::BootstrapRevoked => Err(BOOTSTRAP_REVOKED.to_string()),
        Registered::Moved => Err(HOST_MOVED.to_string()),
    }
}

/// One certificate the Server signed (SRV-state-stores-contract-pair §9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issued {
    #[serde(flatten)]
    pub facts: Facts,
    /// The `instance_uid` of the message that carried the CSR, hex.
    pub instance_uid: String,
    /// On a renewal, the certificate it renewed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub predecessor: Option<CertId>,
    pub issued_ms: u64,
}

/// What a revocation names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Revoked {
    /// A serial under every CA of one role — usually one CA; several while a CA file holds a
    /// rotation.
    Certificate {
        authority: String,
        issuers: Vec<String>,
        serial: String,
    },
}

/// One entry of the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revocation {
    pub id: String,
    pub revoked: Revoked,
    pub revoked_ms: u64,
}

/// Everything the store holds.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ledger {
    pub issued: Vec<Issued>,
    pub revocations: Vec<Revocation>,
    pub hosts: BTreeMap<String, Host>,
    /// The list's one version, as the store holds it, where the store keeps one: PostgreSQL does
    /// (SRV-state-stores-contract-pair §10), the filesystem does not.
    pub version: Option<u64>,
}

/// The ledger's port (DEV-ports-and-adapters): where it is kept. A certificate is written on its
/// own, so a renewal costs one small write however large the register is.
pub trait LedgerStore: Send + Sync {
    /// The persisted ledger, empty when there is none yet.
    ///
    /// # Errors
    /// Returns an error when a ledger exists but cannot be read.
    fn load(&self) -> Result<Ledger, String>;

    /// The one register entry of `id` as stored now, which another instance may have written a
    /// moment ago. A store that is its only writer answers `None`: what the Server holds in
    /// memory is all it holds (SEC-post-quantum-hybrid §43).
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String>;

    /// Whether the register as stored now holds a certificate of `host` that one of `issuers`
    /// issued, which another instance may have written a moment ago: what a move asks to learn
    /// whether its Host has moved (SEC-post-quantum-hybrid §43). A store that is its only
    /// writer answers `false`: what the Server holds in memory is all it holds.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String>;

    /// Writes one register entry.
    ///
    /// # Errors
    /// Returns an error when it cannot be written.
    fn put_issued(&self, issued: &Issued) -> Result<(), String>;

    /// Removes one register entry the prune found expired, with no valid certificate renewed from
    /// it, and answers whether it removed it. A store other instances share removes it only while
    /// it holds no certificate renewed from it that is valid at `now_ms`, whatever the instance
    /// that prunes holds, so a renewal it never took up keeps its chain
    /// (SRV-state-stores-contract-pair §10).
    ///
    /// # Errors
    /// Returns an error when it cannot be removed.
    fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String>;

    /// Writes one register entry, deciding from what is stored: the register's bounds are
    /// counted, and a renewal whose chain holds a revoked certificate is refused, in the write
    /// itself, so both hold for every instance on one store together and no instance with a stale
    /// view can pass them
    /// (SRV-instances-share-one-database §19).
    /// A store that is its only writer decides as [`register_into`] does; the one
    /// that only puts what the Server decided in memory is answered `Registered`.
    /// A move's `bounds.moves_to` is refused as [`Registered::Moved`] by a store other instances
    /// share; a store that is its only writer leaves it to the register in memory, which asks it
    /// under its lock (SEC-post-quantum-hybrid §43).
    ///
    /// # Errors
    /// Returns an error when it cannot be written; the register is then as it was.
    fn register_issued(
        &self,
        issued: &Issued,
        bounds: &RegisterBounds,
    ) -> Result<Registered, String> {
        let _ = bounds;
        self.put_issued(issued).map(|()| Registered::Registered)
    }

    /// [`register_issued`](Self::register_issued), with the Host an approval mints, `mint`, written
    /// in the same write by a store that writes the Hosts by act
    /// ([`writes_hosts_by_act`](Self::writes_hosts_by_act)): its row as `mint` holds it when the
    /// store has none, else its valid until moved forward, so a certificate is never registered
    /// without its Host's row. One that writes the Hosts whole writes `mint` with them. An
    /// approval names the bootstrap certificate its request came with, `bootstrap`: a store that
    /// other instances share refuses it as [`Registered::BootstrapRevoked`] when the list it reads
    /// in the write names it, so a revocation another instance committed before the approval wins
    /// (SEC-admission-bootstrap-ca-optional §28); a store that is its only writer leaves that to
    /// the list in memory.
    ///
    /// # Errors
    /// Returns an error when it cannot be written; the register and the Hosts are then as they
    /// were.
    fn register_minting(
        &self,
        issued: &Issued,
        bounds: &RegisterBounds,
        mint: Option<(&str, &Host)>,
        bootstrap: Option<&CertId>,
    ) -> Result<Registered, String> {
        let _ = (mint, bootstrap);
        self.register_issued(issued, bounds)
    }

    /// Adds `entry` to the list, deciding from what is stored: an entry of the same id is kept, its
    /// issuers widened by those `entry` names beside them ([`widened`]), and a list already
    /// holding `bound` entries takes no more. The bound is counted
    /// in the write itself, so it holds for every instance on one store together
    /// (SRV-instances-share-one-database §19).
    ///
    /// # Errors
    /// Returns an error when it cannot be written; the list is then as it was.
    fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String>;

    /// The list's version as this store's last write of the list left it, where the store keeps
    /// one; `None` on a store that keeps none, as the filesystem.
    fn list_version(&self) -> Option<u64> {
        None
    }

    /// Removes the entry `id` from the list: `false` when the list holds none.
    ///
    /// # Errors
    /// Returns an error when it cannot be written; the list is then as it was.
    fn remove_revocation(&self, id: &str) -> Result<bool, String>;

    /// Binds `instance_uid` to `host`, unless another Host holds it: the binding is one row the
    /// store holds once for every instance
    /// (SRV-instances-share-one-database §19).
    /// A store that is its only writer binds what the Server decided in memory.
    ///
    /// # Errors
    /// Returns an error when it cannot be written.
    fn bind(&self, instance_uid: &str, host: &str) -> Result<Bound, String> {
        let _ = (instance_uid, host);
        Ok(Bound::Bound)
    }

    /// [`bind`](Self::bind), the Host's row made first as `row` holds it when a store that writes
    /// the Hosts by act has none, in the same write, so no binding stands without its Host's row.
    ///
    /// # Errors
    /// Returns an error when it cannot be written; nothing is then written.
    fn bind_seen(&self, instance_uid: &str, host: &str, row: &Host) -> Result<Bound, String> {
        let _ = row;
        self.bind(instance_uid, host)
    }

    /// Releases `instance_uid` from whichever Host the store holds it for, whatever this instance
    /// holds in memory, and answers that Host: `None` when the store holds no binding of it. A
    /// store that is its only writer answers from what it last wrote.
    ///
    /// # Errors
    /// Returns an error when it cannot be written.
    fn unbind(&self, instance_uid: &str) -> Result<Option<String>, String> {
        let _ = instance_uid;
        Ok(None)
    }

    /// Moves the binding of `old` to `new`, for the Host the store holds `old` for, in one write:
    /// `None` when the store holds no binding of `old`, else that Host and how `new` was bound.
    ///
    /// # Errors
    /// Returns an error when it cannot be written; both bindings are then as they were.
    fn rebind(&self, old: &str, new: &str) -> Result<Option<(String, Bound)>, String> {
        let Some(host) = self.unbind(old)? else {
            return Ok(None);
        };
        let bound = self.bind(new, &host)?;
        Ok(Some((host, bound)))
    }

    /// Releases every `instance_uid` bound to `host`: what marking it as a Gateway does, since a
    /// Gateway's Host is bound none (SRV-fleet-record-agents-hosts §16).
    ///
    /// # Errors
    /// Returns an error when it cannot be written.
    fn unbind_host(&self, host: &str) -> Result<(), String> {
        let _ = host;
        Ok(())
    }

    /// Whether the store writes each act on a Host as one transaction on the row it names
    /// ([`write_host_act`](Self::write_host_act)), so no instance writes another instance's change
    /// back from a stale copy; one that is its only writer writes the Hosts whole with
    /// [`save_hosts`](Self::save_hosts) instead.
    fn writes_hosts_by_act(&self) -> bool {
        false
    }

    /// Writes one act on the Hosts, deciding each field from what is stored: a valid until only
    /// moves forward, an approval and a subject are written only into a Host that has no row yet,
    /// a Host is forgotten only while what is stored says it has ended, and a Gateway's mark is
    /// written only for a host that a Host row or a register entry names
    /// (SRV-instances-share-one-database §19).
    /// Answers whether the store knows the host a Gateway's mark names: `false` when
    /// it knows neither, and nothing is then written; every other act answers `true`. A store that
    /// writes the Hosts whole writes nothing here and answers `true`.
    ///
    /// # Errors
    /// Returns an error when it cannot be written; the Hosts are then as they were.
    fn write_host_act(&self, act: &HostAct) -> Result<bool, String> {
        let _ = act;
        Ok(true)
    }

    /// Writes the Hosts as `hosts` holds them, each one that changed since the last write and each
    /// one that is gone, with the `instance_uid`s each speaks for. A store that keeps the bindings
    /// in rows of their own ([`bind`](Self::bind)) writes a Host's own fields here and removes
    /// the bindings of a Host that is gone; the `instance_uid`s it reads back are those rows. One
    /// that writes the Hosts by act ([`writes_hosts_by_act`](Self::writes_hosts_by_act)) is
    /// written so by the Server only through its acts; this writes what an import carries.
    ///
    /// # Errors
    /// Returns an error when they cannot be written.
    fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String>;
}

/// What the store found when it was asked to bind an `instance_uid`.
#[derive(Debug, PartialEq, Eq)]
pub enum Bound {
    /// The `instance_uid` is bound to the Host asked for.
    Bound,
    /// Another Host holds it: this one.
    Taken(String),
    /// The Host asked for is marked as a Gateway, which is bound none
    /// (SRV-fleet-record-agents-hosts §16).
    Gateway,
    /// The Host asked for speaks for [`MAX_UIDS_PER_HOST`] Agents already, as the store counts
    /// them in the transaction that would bind one more.
    Full,
}

/// One act on the Hosts, written as one transaction on the rows it names by a store that writes
/// them so ([`LedgerStore::write_host_act`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostAct {
    /// A Host an approval or a first report makes: written as `entry` holds it when the store has
    /// no row of it, else only its valid until moved forward to `entry`'s.
    Seen { host: String, entry: Host },
    /// Valid untils moved forward, each never back.
    Extended(Vec<(String, u64)>),
    /// A Host marked as a Gateway, or no longer; marking it releases every `instance_uid` bound to
    /// it in the same write. Written only for a host the store knows by its row or a register
    /// entry.
    Gateway { host: String, gateway: bool },
    /// Hosts whose valid until had passed at `now_ms`, forgotten with their bindings, each only
    /// while what is stored still says so.
    Forgotten { hosts: Vec<String>, now_ms: u64 },
}

/// The refusal of a binding another Host holds.
#[must_use]
pub fn bound_elsewhere(instance_uid: &str, host: &str) -> String {
    format!("the Agent {instance_uid} is bound to the host {host}")
}

/// The bounds a register write counts (SRV-state-stores-contract-pair §9).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegisterBounds {
    /// The entries the register may hold before this one: [`MAX_ISSUED`], and for a renewal
    /// [`ENROLMENT_RESERVE`] fewer.
    pub size: usize,
    /// The entries one chain may hold below its root: [`MAX_DESCENDANTS_PER_ROOT`].
    pub per_root: usize,
    /// For a move, the issuers of the kind the Host moves to: the write is refused as
    /// [`Registered::Moved`] when the register holds a certificate of the entry's Host that one of
    /// them issued (SEC-post-quantum-hybrid §43). Empty for every other write.
    pub moves_to: Vec<String>,
}

/// What the store found when it was asked to register a certificate.
#[derive(Debug, PartialEq, Eq)]
pub enum Registered {
    /// The entry is in the register now.
    Registered,
    /// A bound would be passed: the text says which.
    Full(String),
    /// The chain the entry renews holds a revoked certificate.
    Revoked,
    /// The bootstrap certificate an approved request came with is revoked.
    BootstrapRevoked,
    /// A move whose Host holds a certificate of the kind it moves to already, written by this
    /// instance or another one a moment ago.
    Moved,
}

/// The refusal of a register at its size.
pub fn register_full(held: usize) -> String {
    format!("the register holds {held} certificates already")
}

/// The refusal of a chain at its bound.
pub const CHAIN_FULL: &str = "this certificate's chain has been renewed too often";

/// The refusal of a renewal whose chain holds a revoked certificate.
pub const RENEWS_REVOKED: &str = "the certificate this renews, or one it renewed, is revoked";

/// The refusal of an approval whose request came with a bootstrap certificate the list names.
pub const BOOTSTRAP_REVOKED: &str = "the bootstrap certificate the request came with is revoked";

/// The refusal of a move whose Host has moved already, found in the register's write.
pub const HOST_MOVED: &str = "its Host has moved already";

/// Decides a register write from a register a store holds whole, each entry by its predecessor,
/// and the certificates the list names, by the rules of [`LedgerStore::register_issued`]: what a
/// store that is its only writer decides with. An entry of the same id is replaced and counts
/// once.
pub(crate) fn register_into(
    links: &BTreeMap<CertId, Option<CertId>>,
    named: &BTreeSet<CertId>,
    issued: &Issued,
    bounds: &RegisterBounds,
) -> Registered {
    let id = &issued.facts.id;
    let held = links.len() - usize::from(links.contains_key(id));
    if held >= bounds.size {
        return Registered::Full(register_full(held));
    }
    let up = |from: &CertId| {
        let mut chain = vec![from.clone()];
        // A chain is never longer than the register; the bound also ends a damaged cycle.
        for _ in 0..=links.len() {
            match links.get(chain.last().expect("one")).cloned().flatten() {
                Some(predecessor) => chain.push(predecessor),
                None => break,
            }
        }
        chain
    };
    let Some(predecessor) = &issued.predecessor else {
        return Registered::Registered;
    };
    let chain = up(predecessor);
    if chain.iter().any(|at| named.contains(at)) {
        return Registered::Revoked;
    }
    let root = chain.last().expect("one");
    // Each entry's root, every chain walked once.
    let mut roots: BTreeMap<&CertId, &CertId> = BTreeMap::new();
    for start in links.keys() {
        let mut path = Vec::new();
        let mut at = start;
        let found = loop {
            if let Some(known) = roots.get(at) {
                break *known;
            }
            path.push(at);
            match links.get(at).and_then(Option::as_ref) {
                Some(predecessor) if path.len() <= links.len() => at = predecessor,
                _ => break at,
            }
        };
        for on in path {
            roots.insert(on, found);
        }
    }
    let below = links
        .keys()
        .filter(|at| *at != id && roots.get(at).copied() == Some(root))
        .count();
    if below >= bounds.per_root {
        return Registered::Full(CHAIN_FULL.to_string());
    }
    Registered::Registered
}

/// Every certificate `revocations` name, by issuer and serial.
pub(crate) fn named_in(revocations: &[Revocation]) -> BTreeSet<CertId> {
    revocations
        .iter()
        .flat_map(|entry| {
            let Revoked::Certificate {
                issuers, serial, ..
            } = &entry.revoked;
            issuers.iter().map(|issuer| CertId {
                issuer: issuer.clone(),
                serial: serial.clone(),
            })
        })
        .collect()
}

/// What the store found when it was asked to add a revocation.
#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    /// The entry is on the list now.
    Added,
    /// The list held an entry revoking the same: this one, unchanged.
    Present(Revocation),
    /// The list held an entry of the same id under fewer issuers: this one, now under the issuers
    /// of both.
    Widened(Revocation),
    /// The list is at its bound.
    Full,
}

/// Adds `entry` to a list a store holds whole, by the rules of
/// [`LedgerStore::add_revocation`]: what a store that is its only writer decides with.
pub(crate) fn add_to(list: &mut Vec<Revocation>, entry: &Revocation, bound: usize) -> Added {
    if let Some(held) = list.iter_mut().find(|held| held.id == entry.id) {
        return match widened(held, entry) {
            Some(wider) => {
                *held = wider.clone();
                Added::Widened(wider)
            }
            None => Added::Present(held.clone()),
        };
    }
    if list.len() >= bound {
        return Added::Full;
    }
    list.push(entry.clone());
    Added::Added
}

/// The entry `held` under the issuers of both it and `entry`, when `entry`, of the same id, names
/// an issuer `held` does not: a serial revoked under one CA of a rotation and again under the CA
/// file of both is revoked under both (SEC-admission-bootstrap-ca-optional §27).
/// `None` when `held` covers `entry` already. It keeps the time `held` was revoked.
#[must_use]
pub fn widened(held: &Revocation, entry: &Revocation) -> Option<Revocation> {
    let Revoked::Certificate {
        authority,
        issuers,
        serial,
    } = &held.revoked;
    let Revoked::Certificate { issuers: more, .. } = &entry.revoked;
    let added: Vec<&String> = more
        .iter()
        .filter(|issuer| !issuers.contains(issuer))
        .collect();
    if added.is_empty() {
        return None;
    }
    let mut issuers = issuers.clone();
    issuers.extend(added.into_iter().cloned());
    Some(Revocation {
        id: held.id.clone(),
        revoked: Revoked::Certificate {
            authority: authority.clone(),
            issuers,
            serial: serial.clone(),
        },
        revoked_ms: held.revoked_ms,
    })
}

/// Removes the entry `id` from a list a store holds whole: whether it held one.
pub(crate) fn remove_from(list: &mut Vec<Revocation>, id: &str) -> bool {
    let before = list.len();
    list.retain(|entry| entry.id != id);
    list.len() != before
}

/// Why a revocation was refused.
#[derive(Debug, PartialEq, Eq)]
pub enum RevokeError {
    /// The request names nothing that could be revoked; the text says why.
    Invalid(String),
    /// The list is at [`MAX_REVOCATIONS`].
    Full,
    /// The store answered an error. Whether it holds `attempted` is unknown: a write whose answer
    /// was lost, or a file renamed into place before its directory failed to sync, may have
    /// landed.
    Store {
        error: String,
        attempted: Box<Revocation>,
    },
}

/// The register and the list, in memory and in their store.
pub struct Revocations {
    store: Box<dyn LedgerStore>,
    clock: Arc<dyn Clock>,
    authorities: Vec<Authority>,
    state: Mutex<State>,
    /// The version of the hosts last written: one write at a time, never an older over a newer.
    hosts_written: Mutex<u64>,
    /// Held by a reload for its whole course, so two reloads never swap an older read over a newer
    /// one; no check takes it.
    reloading: Mutex<()>,
    changes: watch::Sender<u64>,
}

struct State {
    issued: BTreeMap<CertId, Issued>,
    revocations: Vec<Revocation>,
    /// The root of every entry's chain: the first certificate, registered or not, it descends
    /// from; an enrolment is its own root.
    roots: BTreeMap<CertId, CertId>,
    /// How many register entries descend from each root.
    descendants: BTreeMap<CertId, usize>,
    /// The earliest `not_after` in the register, or valid until of a Host: nothing can be pruned
    /// before it.
    earliest_expiry_ms: u64,
    hosts: BTreeMap<String, Host>,
    /// Counts the changes to `hosts`.
    hosts_version: u64,
    /// The list's version in the store, where it keeps one: as last read, or as this instance's
    /// own last write left it.
    list_version: Option<u64>,
    /// Which host each bound `instance_uid` belongs to, hex.
    owners: BTreeMap<String, String>,
    /// Every revoked certificate, once built: `None` after a change it has not caught up with.
    revoked: Option<BTreeSet<CertId>>,
    /// Counts this instance's own acts on the trust state, each bumped under the lock the act
    /// writes the store under: a reload that reads the store outside the lock swaps its read in
    /// only while this has not moved since the read began
    /// ([`Revocations::reload_ledger`]).
    acts: u64,
    /// The bindings to each Host this instance is writing with the lock let go, counted against
    /// the Host's bound beside those it holds.
    binding: BTreeMap<String, usize>,
    /// How often the revoked set was built.
    #[cfg(test)]
    rebuilds: usize,
}

/// Which Host each `instance_uid` the Hosts list belongs to.
fn owners_of(hosts: &BTreeMap<String, Host>) -> BTreeMap<String, String> {
    hosts
        .iter()
        .flat_map(|(host, entry)| {
            entry
                .instance_uids
                .iter()
                .map(move |uid| (uid.clone(), host.clone()))
        })
        .collect()
}

impl State {
    /// The state `ledger` holds, every chain's root and count built.
    fn loaded(ledger: Ledger) -> Self {
        let mut state = State {
            issued: BTreeMap::new(),
            revocations: ledger.revocations,
            roots: BTreeMap::new(),
            descendants: BTreeMap::new(),
            earliest_expiry_ms: u64::MAX,
            owners: owners_of(&ledger.hosts),
            hosts: ledger.hosts,
            hosts_version: 0,
            list_version: ledger.version,
            revoked: None,
            acts: 0,
            binding: BTreeMap::new(),
            #[cfg(test)]
            rebuilds: 0,
        };
        state.take_up_register(ledger.issued);
        state
    }

    /// Takes up the version this instance's own write of the list left, `written`, when it follows
    /// the one held: then no other instance wrote between, and the list held is the one the
    /// version names. Otherwise the list held is not the one any version names, so none is held
    /// until the list is read again: the `ETag` served meanwhile is the body's hash, which no
    /// version matches, and the next notification or renewal reads the list again.
    fn took_up_own_write(&mut self, written: Option<u64>) {
        self.list_version = written.filter(|_| written == self.list_version.map(|held| held + 1));
    }

    /// Counts an act of this instance's own on the trust state: called under the lock the act's
    /// write to the store is made under.
    fn acted(&mut self) {
        self.acts += 1;
    }

    /// Takes up `issued` as the register, with every entry's root, every root's count, and the
    /// earliest end a prune waits for.
    fn take_up_register(&mut self, issued: Vec<Issued>) {
        self.issued.clear();
        self.roots.clear();
        self.descendants.clear();
        self.earliest_expiry_ms = u64::MAX;
        for issued in issued {
            self.earliest_expiry_ms = self.earliest_expiry_ms.min(issued.facts.not_after_ms);
            self.issued.insert(issued.facts.id.clone(), issued);
        }
        // A Host's valid until may pass before any certificate in the register expires
        // (SRV-fleet-record-agents-hosts §15); one written before it had a valid until is pruned at
        // once, so it takes the register's latest `not_after` for it.
        for host in self.hosts.values().filter(|host| !host.gateway) {
            self.earliest_expiry_ms = self
                .earliest_expiry_ms
                .min(host.valid_until_ms.unwrap_or(0));
        }
        // Each root by the predecessor links themselves, not by the order entries load in.
        let ids: Vec<CertId> = self.issued.keys().cloned().collect();
        for id in ids {
            let root = self.chain_root(&id);
            *self.descendants.entry(root.clone()).or_default() += 1;
            self.roots.insert(id, root);
        }
        self.revoked = None;
    }

    /// Every certificate the list names, by issuer and serial.
    fn named(&self) -> BTreeSet<CertId> {
        named_in(&self.revocations)
    }

    /// Every revoked certificate (SEC-admission-bootstrap-ca-optional §28), built once after the
    /// list or the register changed.
    fn revoked(&mut self) -> &BTreeSet<CertId> {
        let revoked = match self.revoked.take() {
            Some(revoked) => revoked,
            None => {
                #[cfg(test)]
                {
                    self.rebuilds += 1;
                }
                self.resolve()
            }
        };
        self.revoked.insert(revoked)
    }

    /// The certificates the list names, and every register entry that renewed one of them, each
    /// chain walked once.
    fn resolve(&self) -> BTreeSet<CertId> {
        let mut revoked = self.named();
        if revoked.is_empty() {
            return revoked;
        }
        let mut answered: BTreeMap<&CertId, bool> = BTreeMap::new();
        for id in self.issued.keys() {
            let mut path = Vec::new();
            let mut current = Some(id);
            let mut found = false;
            // A chain is never longer than the register; the bound also ends a cycle a damaged
            // file could hold.
            for _ in 0..=self.issued.len() {
                let Some(at) = current else { break };
                if let Some(&known) = answered.get(at) {
                    found = known;
                    break;
                }
                if revoked.contains(at) {
                    found = true;
                    break;
                }
                path.push(at);
                current = self
                    .issued
                    .get(at)
                    .and_then(|issued| issued.predecessor.as_ref());
            }
            for at in path {
                answered.insert(at, found);
            }
        }
        revoked.extend(
            answered
                .into_iter()
                .filter(|(_, found)| *found)
                .map(|(id, _)| id.clone()),
        );
        revoked
    }

    /// The root of a registered entry's chain, by walking its predecessor links.
    fn chain_root(&self, id: &CertId) -> CertId {
        let mut current = id.clone();
        // A chain is never longer than the register; the bound also ends a damaged cycle.
        for _ in 0..=self.issued.len() {
            match self
                .issued
                .get(&current)
                .and_then(|issued| issued.predecessor.clone())
            {
                None => return current,
                Some(predecessor) => current = predecessor,
            }
        }
        current
    }

    /// The root a certificate `id` renewing `predecessor` has.
    fn root_below(&self, predecessor: Option<&CertId>, id: &CertId) -> CertId {
        match predecessor {
            None => id.clone(),
            Some(predecessor) => self
                .roots
                .get(predecessor)
                .cloned()
                .unwrap_or_else(|| predecessor.clone()),
        }
    }

    fn insert(&mut self, issued: Issued) {
        let id = issued.facts.id.clone();
        self.remove(&id);
        // A renewal of a revoked certificate is revoked, and so is whatever already names it as
        // its predecessor: built anew. Any other new entry changes no answer.
        if let (Some(revoked), Some(predecessor)) = (&self.revoked, &issued.predecessor) {
            if revoked.contains(predecessor) && !revoked.contains(&id) {
                self.revoked = None;
            }
        }
        let root = self.root_below(issued.predecessor.as_ref(), &id);
        *self.descendants.entry(root.clone()).or_default() += 1;
        self.roots.insert(id.clone(), root);
        self.earliest_expiry_ms = self.earliest_expiry_ms.min(issued.facts.not_after_ms);
        self.issued.insert(id, issued);
    }

    fn remove(&mut self, id: &CertId) {
        if self.issued.remove(id).is_none() {
            return;
        }
        self.revoked = None;
        if let Some(root) = self.roots.remove(id) {
            if let Some(count) = self.descendants.get_mut(&root) {
                *count -= 1;
                if *count == 0 {
                    self.descendants.remove(&root);
                }
            }
        }
    }
}

impl Revocations {
    /// Loads the ledger, and drops what expired while the Server was down.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn open(
        store: Box<dyn LedgerStore>,
        clock: Arc<dyn Clock>,
        authorities: Vec<Authority>,
    ) -> Result<Self, String> {
        let ledger = store.load()?;
        let revocations = Revocations {
            authorities,
            state: Mutex::new(State::loaded(ledger)),
            store,
            clock,
            hosts_written: Mutex::new(0),
            reloading: Mutex::new(()),
            changes: watch::channel(0).0,
        };
        let forgotten = {
            let mut state = revocations.state.lock().expect("revocation lock");
            revocations.prune(&mut state)?
        };
        revocations.write_forgotten(forgotten);
        Ok(revocations)
    }

    /// The CA an issuer hash belongs to, when it is one of this Server's.
    #[must_use]
    pub fn authority_of(&self, issuer: &str) -> Option<&Authority> {
        self.authorities.iter().find(|a| a.subject == issuer)
    }

    /// The register entry of a certificate, if the client CA signed it.
    #[must_use]
    pub fn issued_entry(&self, id: &CertId) -> Option<Issued> {
        self.state
            .lock()
            .expect("revocation lock")
            .issued
            .get(id)
            .cloned()
    }

    /// The register entry of a certificate as this instance holds it, else as the store holds it
    /// now, since another instance may have registered it a moment ago: what a renewal carries
    /// on from (SEC-post-quantum-hybrid §43).
    ///
    /// # Errors
    /// Returns an error when the store cannot be read; the certificate is then not known to be
    /// outside the register.
    pub fn registered(&self, id: &CertId) -> Result<Option<Issued>, String> {
        match self.issued_entry(id) {
            Some(entry) => Ok(Some(entry)),
            None => self.store.read_issued(id),
        }
    }

    /// Whether the chain of predecessors of the registered certificate `id` goes back, through
    /// the register, to an enrolment: an entry without a predecessor, which an operator's
    /// approval registers (SRV-state-stores-contract-pair §9, SEC-post-quantum-hybrid §43).
    /// A chain that leaves the register, at a certificate the Server did not sign, does not.
    /// Each link is read as [`registered`](Self::registered) reads it. An entry `Admission::open`
    /// registers, which no Server serves, has no predecessor either and so counts as a root.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read.
    pub fn rooted_in_enrolment(&self, id: &CertId) -> Result<bool, String> {
        let mut current = id.clone();
        // A chain is never longer than the register; the bound also ends a damaged cycle.
        for _ in 0..=MAX_ISSUED {
            match self.registered(&current)? {
                None => return Ok(false),
                Some(entry) => match entry.predecessor {
                    None => return Ok(true),
                    Some(predecessor) => current = predecessor,
                },
            }
        }
        Ok(false)
    }

    /// Whether the register holds a certificate of `host` whose issuer `issued_by` picks: as this
    /// instance holds it, else as the store holds it now, asked for the issuers among this
    /// Server's authorities that `issued_by` picks, as another instance may have registered one
    /// a moment ago (SEC-post-quantum-hybrid §43).
    ///
    /// # Errors
    /// Returns an error when the store cannot be read; the Host is then not known not to hold one.
    pub fn host_holds(&self, host: &str, issued_by: impl Fn(&str) -> bool) -> Result<bool, String> {
        let held = self
            .state
            .lock()
            .expect("revocation lock")
            .issued
            .values()
            .any(|issued| {
                issued.facts.host.as_deref() == Some(host) && issued_by(&issued.facts.id.issuer)
            });
        if held {
            return Ok(true);
        }
        let issuers: Vec<String> = self
            .authorities
            .iter()
            .map(|authority| authority.subject.clone())
            .filter(|issuer| issued_by(issuer))
            .collect();
        if issuers.is_empty() {
            return Ok(false);
        }
        self.store.host_holds(host, &issuers)
    }

    /// Records a certificate the client CA signed, before it is handed out
    /// (SRV-state-stores-contract-pair §9).
    ///
    /// # Errors
    /// Returns an error when the register is full — for a renewal, [`ENROLMENT_RESERVE`] short of
    /// full — when the chain already holds [`MAX_DESCENDANTS_PER_ROOT`] certificates, or when the
    /// store cannot write it; the certificate must then not be offered.
    pub fn record(
        &self,
        facts: Facts,
        instance_uid: &[u8],
        predecessor: Option<CertId>,
    ) -> Result<(), String> {
        self.record_with(facts, instance_uid, predecessor, None)
    }

    /// [`record`](Self::record) for a **move**, a certificate of the kind whose issuers
    /// `issued_by` picks that renews one of another kind (SEC-post-quantum-hybrid §43).
    /// Whether the Host holds a certificate of that kind is asked again in the write itself:
    /// under this register's lock, against what this instance holds, and by the store in the
    /// transaction that writes the entry, against what every instance on it holds. So of two
    /// moves of one Host that each found it not moved, on one instance or on two, one is written
    /// and the other is refused with [`HOST_MOVED`].
    ///
    /// # Errors
    /// Returns [`HOST_MOVED`] when the Host has moved already, and otherwise what
    /// [`record`](Self::record) returns.
    pub fn record_move(
        &self,
        facts: Facts,
        instance_uid: &[u8],
        predecessor: Option<CertId>,
        issued_by: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        self.record_with(facts, instance_uid, predecessor, Some(issued_by))
    }

    /// Prepares the register entry of a certificate an approval signed, and the Host it mints,
    /// without writing either: they are written with the decision on its request
    /// ([`register_approved`](Self::register_approved), or the enrolment store's own transaction
    /// and then [`took_up_approved`](Self::took_up_approved)), so a decision that is not written
    /// leaves neither (SRV-state-stores-contract-pair §9). The bounds are checked against what this
    /// instance holds; the write counts them again. The bootstrap certificate the request came
    /// with, `bootstrap`, is checked against the list: a revoked one is refused with
    /// [`BOOTSTRAP_REVOKED`], here and in the write (SEC-admission-bootstrap-ca-optional §28).
    ///
    /// # Errors
    /// Returns an error when the register is full, when the host holds as many valid
    /// certificates as it may, or for a revoked bootstrap certificate.
    pub fn prepare_approved(
        &self,
        facts: Facts,
        instance_uid: &[u8],
        bootstrap: Option<&CertId>,
    ) -> Result<Approved, String> {
        let mut state = self.state.lock().expect("revocation lock");
        // The prune is an act on the trust state.
        state.acted();
        if bootstrap.is_some_and(|bootstrap| state.revoked().contains(bootstrap)) {
            return Err(BOOTSTRAP_REVOKED.to_string());
        }
        let forgotten = self.prune(&mut state)?;
        let bounds = self.bounds_for(&state, &facts, None);
        let approved = bounds.map(|bounds| Approved {
            mint: facts.host.clone().map(|host| {
                (
                    host,
                    Host {
                        subject: facts.subject_values.clone(),
                        approved_ms: Some(self.clock.now_ms()),
                        valid_until_ms: Some(facts.not_after_ms),
                        ..Host::default()
                    },
                )
            }),
            issued: Issued {
                facts,
                instance_uid: hex::encode(instance_uid),
                predecessor: None,
                issued_ms: self.clock.now_ms(),
            },
            bounds,
            bootstrap: bootstrap.cloned(),
        });
        drop(state);
        self.write_forgotten(forgotten);
        approved
    }

    /// Writes what [`prepare_approved`](Self::prepare_approved) prepared through this register's
    /// own store, and takes it up: what an approval does once its decision is written to a store
    /// that does not write the register in the decision's own transaction
    /// (SRV-state-stores-contract-pair §9).
    ///
    /// # Errors
    /// Returns an error when the write refuses it, as [`record`](Self::record) does and with
    /// [`BOOTSTRAP_REVOKED`], or cannot be made; nothing is then taken up.
    pub fn register_approved(&self, approved: &Approved) -> Result<(), String> {
        let mut state = self.state.lock().expect("revocation lock");
        state.acted();
        if approved
            .bootstrap
            .as_ref()
            .is_some_and(|bootstrap| state.revoked().contains(bootstrap))
        {
            return Err(BOOTSTRAP_REVOKED.to_string());
        }
        refusal(self.store.register_minting(
            &approved.issued,
            &approved.bounds,
            approved.mint(),
            approved.bootstrap.as_ref(),
        )?)?;
        state.took_up_own_write(self.store.list_version());
        self.take_up_approved(state, approved);
        Ok(())
    }

    /// Takes up what an enrolment store wrote of `approved` in the transaction that decided its
    /// request, once that transaction committed (SRV-state-stores-contract-pair §9): the register
    /// entry and the Host, which the store wrote by act, in memory alone, and the list's version
    /// that transaction left, `written`, where it is known (SRV-state-stores-contract-pair §10). An
    /// approval whose commit was read back names none, and the list is then read again before a
    /// version is held.
    pub fn took_up_approved(&self, approved: &Approved, written: Option<u64>) {
        let mut state = self.state.lock().expect("revocation lock");
        state.acted();
        state.took_up_own_write(written);
        self.take_up_approved(state, approved);
    }

    fn take_up_approved(&self, mut state: std::sync::MutexGuard<'_, State>, approved: &Approved) {
        state.insert(approved.issued.clone());
        let not_after = approved.issued.facts.not_after_ms;
        let changed = match &approved.mint {
            Some((host, entry)) => match state.hosts.get_mut(host) {
                Some(held) => held.extend(not_after),
                None => {
                    state.hosts.insert(host.clone(), entry.clone());
                    true
                }
            },
            None => false,
        };
        // A store that writes the Hosts by act wrote the Host with the entry.
        if !changed || self.store.writes_hosts_by_act() {
            return;
        }
        let hosts = Self::hosts_changed(&mut state);
        drop(state);
        self.write_forgotten(Some(hosts));
    }

    fn record_with(
        &self,
        facts: Facts,
        instance_uid: &[u8],
        predecessor: Option<CertId>,
        moves_to: Option<&dyn Fn(&str) -> bool>,
    ) -> Result<(), String> {
        let mut state = self.state.lock().expect("revocation lock");
        // A move's check, again under the lock the write is made under, so two moves of one Host
        // on this instance cannot both pass it; the store asks it again in its own write.
        let moves_to = match (moves_to, &facts.host) {
            (Some(issued_by), Some(host)) => {
                let held = state.issued.values().any(|issued| {
                    issued.facts.host.as_ref() == Some(host) && issued_by(&issued.facts.id.issuer)
                });
                if held {
                    return Err(HOST_MOVED.to_string());
                }
                self.authorities
                    .iter()
                    .map(|authority| authority.subject.clone())
                    .filter(|issuer| issued_by(issuer))
                    .collect()
            }
            _ => Vec::new(),
        };
        // The prune and the register's write below are acts on the trust state.
        state.acted();
        let forgotten = self.prune(&mut state)?;
        // The approval that mints a host id writes the Host (SRV-fleet-record-agents-hosts §15): an
        // issuance that renews nothing and names a host the register does not know yet. A store
        // that writes the Hosts by act writes it with the register entry, so neither stands without
        // the other.
        let mint = match (&predecessor, &facts.host) {
            (None, Some(host)) if !state.hosts.contains_key(host) => Some((
                host.clone(),
                Host {
                    subject: facts.subject_values.clone(),
                    approved_ms: Some(self.clock.now_ms()),
                    valid_until_ms: Some(facts.not_after_ms),
                    ..Host::default()
                },
            )),
            _ => None,
        };
        let recorded = self.admit(
            &mut state,
            facts.clone(),
            instance_uid,
            predecessor,
            mint.as_ref().map(|(host, entry)| (host.as_str(), entry)),
            moves_to,
        );
        // Every issuance moves its Host's valid until forward (SRV-fleet-record-agents-hosts §15).
        let act = match (&recorded, mint, &facts.host) {
            (Ok(()), Some((host, entry)), _) => {
                state.hosts.insert(host.clone(), entry.clone());
                let by_act = self.store.writes_hosts_by_act();
                (!by_act).then_some(HostAct::Seen { host, entry })
            }
            (Ok(()), _, Some(host))
                if state
                    .hosts
                    .get_mut(host)
                    .is_some_and(|entry| entry.extend(facts.not_after_ms)) =>
            {
                Some(HostAct::Extended(vec![(host.clone(), facts.not_after_ms)]))
            }
            _ => None,
        };
        if self.store.writes_hosts_by_act() {
            // Written under the lock and counted, so a reload this instance reads meanwhile is not
            // swapped in without it.
            if let Some(act) = act {
                self.write_act_logged(&act);
            }
            return recorded;
        }
        let hosts = if act.is_some() {
            Some(Self::hosts_changed(&mut state))
        } else {
            forgotten
        };
        drop(state);
        self.write_forgotten(hosts);
        recorded
    }

    fn admit(
        &self,
        state: &mut State,
        facts: Facts,
        instance_uid: &[u8],
        predecessor: Option<CertId>,
        mint: Option<(&str, &Host)>,
        moves_to: Vec<String>,
    ) -> Result<(), String> {
        let bounds = RegisterBounds {
            moves_to,
            ..self.bounds_for(state, &facts, predecessor.as_ref())?
        };
        let issued = Issued {
            facts,
            instance_uid: hex::encode(instance_uid),
            predecessor,
            issued_ms: self.clock.now_ms(),
        };
        refusal(self.store.register_minting(&issued, &bounds, mint, None)?)?;
        state.took_up_own_write(self.store.list_version());
        state.insert(issued);
        Ok(())
    }

    /// The bounds a register write of `facts` counts, once what this instance holds passes them:
    /// the register's size, the chain's below its root, and the host's valid certificates.
    fn bounds_for(
        &self,
        state: &State,
        facts: &Facts,
        predecessor: Option<&CertId>,
    ) -> Result<RegisterBounds, String> {
        let limit = if predecessor.is_some() {
            MAX_ISSUED - ENROLMENT_RESERVE
        } else {
            MAX_ISSUED
        };
        if state.issued.len() >= limit {
            return Err(register_full(state.issued.len()));
        }
        let root = state.root_below(predecessor, &facts.id);
        if state.descendants.get(&root).copied().unwrap_or(0) >= MAX_DESCENDANTS_PER_ROOT {
            return Err(CHAIN_FULL.to_string());
        }
        if let Some(host) = &facts.host {
            let now = self.clock.now_ms();
            let live = state
                .issued
                .values()
                .filter(|issued| {
                    issued.facts.host.as_ref() == Some(host) && issued.facts.not_after_ms > now
                })
                .count();
            if live >= MAX_PER_HOST {
                return Err(format!(
                    "the host already holds {MAX_PER_HOST} valid certificates — one is renewed \
                     when it has run two thirds of its life"
                ));
            }
        }
        Ok(RegisterBounds {
            size: limit,
            per_root: MAX_DESCENDANTS_PER_ROOT,
            moves_to: Vec::new(),
        })
    }

    /// Whether a connection presenting a certificate of `host` may report for `instance_uid`
    /// (SEC-enrolment-bootstrap-or-token §17), binding nothing:
    /// [`check_report`](Self::check_report) binds it once the report is admitted.
    ///
    /// # Errors
    /// Returns the refusal.
    pub fn may_report(&self, host: &str, instance_uid: &[u8]) -> Result<(), String> {
        let state = self.state.lock().expect("revocation lock");
        Self::admits(&state, host, &hex::encode(instance_uid)).map(|_| ())
    }

    /// Whether a connection presenting a certificate of `host` may report for `instance_uid`
    /// (SEC-enrolment-bootstrap-or-token §17). An `instance_uid` first heard from a host is bound
    /// to it; one bound to another host is refused. A Gateway's certificate binds nothing — it
    /// carries other hosts' Agents. A certificate an operator provisioned with a host id makes its
    /// Host here, at its first report, with `subject` — the values of the certificate it presented
    /// (SRV-fleet-record-agents-hosts §15). Every admitted report moves the Host's valid until
    /// forward to `not_after_ms`, the end of the certificate it presented
    /// (SRV-fleet-record-agents-hosts §15).
    ///
    /// # Errors
    /// Returns the refusal, or an error when a new binding cannot be written.
    pub fn check_report(
        &self,
        host: &str,
        subject: &SubjectValues,
        not_after_ms: u64,
        instance_uid: &[u8],
    ) -> Result<(), String> {
        let uid = hex::encode(instance_uid);
        let mut state = self.state.lock().expect("revocation lock");
        let row = Host {
            subject: subject.clone(),
            valid_until_ms: Some(not_after_ms),
            ..Host::default()
        };
        if self.store.writes_hosts_by_act() {
            return self.check_report_by_act(state, host, subject, not_after_ms, &uid, &row);
        }
        let binds = Self::admits(&state, host, &uid)? && self.bind(&mut state, &uid, host, &row)?;
        if binds {
            state
                .hosts
                .entry(host.to_string())
                .or_insert_with(|| Host {
                    subject: subject.clone(),
                    ..Host::default()
                })
                .instance_uids
                .insert(uid.clone());
        }
        let extended = state
            .hosts
            .get_mut(host)
            .is_some_and(|entry| entry.extend(not_after_ms));
        if extended {
            state.earliest_expiry_ms = state.earliest_expiry_ms.min(not_after_ms);
            state.acted();
        }
        if !(binds || extended) {
            return Ok(());
        }
        if self.store.writes_hosts_by_act() {
            let Some(entry) = state.hosts.get(host).cloned() else {
                return Ok(());
            };
            return self
                .store
                .write_host_act(&HostAct::Seen {
                    host: host.to_string(),
                    entry,
                })
                .map(drop);
        }
        self.save_hosts(state)
    }

    /// [`check_report`](Self::check_report) on a store that writes each act on the Hosts as one
    /// write on the rows it names, as the PostgreSQL store does: the store's writes are made with
    /// the lock let go, so no check, no handshake and no other report waits for them.
    ///
    /// Under the lock it is decided whether the report binds, and the binding is counted against
    /// the Host's bound until it is taken up. The binding is written, and taken up under the lock
    /// as an act of this instance's own, which a reload whose read began before it does not
    /// swap in over ([`reload_ledger`](Self::reload_ledger)). The Host's valid until is moved
    /// forward in memory as it is taken up, then written, and moved forward again under the lock
    /// as another act once it is written: a reload that read the store before that write
    /// committed, and was swapped in meanwhile, does not leave it moved back. The store decides a
    /// binding another Host holds, and a valid until only moves forward there.
    fn check_report_by_act(
        &self,
        mut state: MutexGuard<'_, State>,
        host: &str,
        subject: &SubjectValues,
        not_after_ms: u64,
        uid: &str,
        row: &Host,
    ) -> Result<(), String> {
        let binds = Self::admits(&state, host, uid)?;
        if binds {
            *state.binding.entry(host.to_string()).or_default() += 1;
        }
        drop(state);
        let bound = if binds {
            Some(self.store.bind_seen(uid, host, row))
        } else {
            None
        };
        let mut state = self.state.lock().expect("revocation lock");
        if binds {
            if let Some(binding) = state.binding.get_mut(host) {
                *binding -= 1;
                if *binding == 0 {
                    state.binding.remove(host);
                }
            }
        }
        let binds = match bound {
            None => false,
            Some(bound) => {
                state.acted();
                Self::take_up(&mut state, uid, host, bound?)?
            }
        };
        if binds {
            state
                .hosts
                .entry(host.to_string())
                .or_insert_with(|| Host {
                    subject: subject.clone(),
                    ..Host::default()
                })
                .instance_uids
                .insert(uid.to_string());
        }
        let extended = state
            .hosts
            .get_mut(host)
            .is_some_and(|entry| entry.extend(not_after_ms));
        if extended {
            state.earliest_expiry_ms = state.earliest_expiry_ms.min(not_after_ms);
            state.acted();
        }
        if !(binds || extended) {
            return Ok(());
        }
        let Some(entry) = state.hosts.get(host).cloned() else {
            return Ok(());
        };
        drop(state);
        self.store.write_host_act(&HostAct::Seen {
            host: host.to_string(),
            entry,
        })?;
        let mut state = self.state.lock().expect("revocation lock");
        if let Some(entry) = state.hosts.get_mut(host) {
            entry.extend(not_after_ms);
        }
        state.acted();
        Ok(())
    }

    /// Releases `instance_uid` from the Host it is bound to, when an operator forgets its Agent
    /// (SRV-fleet-record-agents-hosts §10): the next host that reports it binds it.
    ///
    /// # Errors
    /// Returns an error when the release cannot be written; nothing is released then.
    pub fn release(&self, instance_uid: &[u8]) -> Result<(), String> {
        let uid = hex::encode(instance_uid);
        let mut state = self.state.lock().expect("revocation lock");
        state.acted();
        // The store answers for the binding, as another instance may have made it after this one
        // last read the Hosts.
        let stored = self.store.unbind(&uid)?;
        let held = state.owners.remove(&uid);
        for host in [stored, held].into_iter().flatten() {
            if let Some(entry) = state.hosts.get_mut(&host) {
                entry.instance_uids.remove(&uid);
            }
        }
        if self.store.writes_hosts_by_act() {
            return Ok(());
        }
        self.save_hosts(state)
    }

    /// Binds `uid` to `host` in the store and in `state`, and answers whether it is bound. A
    /// binding another Host holds refuses it, naming that Host, and is what `state` holds from
    /// then on; a Host the store holds marked as a Gateway is bound none.
    fn bind(&self, state: &mut State, uid: &str, host: &str, row: &Host) -> Result<bool, String> {
        state.acted();
        let bound = self.store.bind_seen(uid, host, row)?;
        Self::take_up(state, uid, host, bound)
    }

    /// Takes up in `state` what the store answered for binding `uid` to `host`: whether it is
    /// bound.
    fn take_up(state: &mut State, uid: &str, host: &str, bound: Bound) -> Result<bool, String> {
        match bound {
            Bound::Bound => {
                state.owners.insert(uid.to_string(), host.to_string());
                Ok(true)
            }
            Bound::Taken(holder) => {
                if let Some(entry) = state.hosts.get_mut(&holder) {
                    entry.instance_uids.insert(uid.to_string());
                }
                state.owners.insert(uid.to_string(), holder.clone());
                Err(bound_elsewhere(uid, &holder))
            }
            Bound::Gateway => {
                if let Some(entry) = state.hosts.get_mut(host) {
                    entry.gateway = true;
                    entry.instance_uids.clear();
                }
                state.owners.retain(|_, owner| owner != host);
                Ok(false)
            }
            Bound::Full => Err(format!(
                "this host already speaks for {MAX_UIDS_PER_HOST} Agents"
            )),
        }
    }

    /// Whether `host` may report for `uid`, and whether that would bind it.
    fn admits(state: &State, host: &str, uid: &str) -> Result<bool, String> {
        if state.hosts.get(host).is_some_and(|entry| entry.gateway) {
            return Ok(false);
        }
        match state.owners.get(uid) {
            Some(owner) if owner == host => return Ok(false),
            Some(owner) => {
                let owner_is_gateway = state.hosts.get(owner).is_some_and(|entry| entry.gateway);
                if !owner_is_gateway {
                    return Err("this certificate belongs to another host than that Agent's".into());
                }
            }
            None => {}
        }
        let binding = state.binding.get(host).copied().unwrap_or(0);
        if state
            .hosts
            .get(host)
            .map_or(0, |entry| entry.instance_uids.len())
            .saturating_add(binding)
            >= MAX_UIDS_PER_HOST
        {
            return Err(format!(
                "this host already speaks for {MAX_UIDS_PER_HOST} Agents"
            ));
        }
        Ok(true)
    }

    /// The host the register binds `instance_uid` to, if it binds it to one.
    #[must_use]
    pub fn bound_host(&self, instance_uid: &[u8]) -> Option<String> {
        self.state
            .lock()
            .expect("revocation lock")
            .owners
            .get(&hex::encode(instance_uid))
            .cloned()
    }

    /// The Agents a certificate naming `host` speaks for (SRV-fleet-record-agents-hosts §16): the
    /// `instance_uid`s bound to it, or any Agent for a host marked as a Gateway. A host the
    /// register does not know speaks for none.
    #[must_use]
    pub fn speaks_for(&self, host: &str) -> SpeaksFor {
        let state = self.state.lock().expect("revocation lock");
        match state.hosts.get(host) {
            Some(entry) if entry.gateway => SpeaksFor::Any,
            Some(entry) => SpeaksFor::Agents(entry.instance_uids.clone()),
            None => SpeaksFor::Agents(BTreeSet::new()),
        }
    }

    /// Moves a binding to the `instance_uid` the Server re-keyed an Agent to — a re-key never
    /// orphans a host's certificate (SEC-enrolment-bootstrap-or-token §17).
    ///
    /// # Errors
    /// Returns an error when the binding cannot be written.
    pub fn rebind(&self, old: &[u8], new: &[u8]) -> Result<(), String> {
        let (old, new) = (hex::encode(old), hex::encode(new));
        let mut state = self.state.lock().expect("revocation lock");
        state.acted();
        let held = state.owners.remove(&old);
        if let Some(host) = &held {
            if let Some(entry) = state.hosts.get_mut(host) {
                entry.instance_uids.remove(&old);
            }
        }
        // The store moves the binding it holds, whatever this instance holds in memory. A store
        // that is its only writer answers from what it last wrote, so the binding this instance
        // holds is the one it moves.
        let by_act = self.store.writes_hosts_by_act();
        let moved = self.store.rebind(&old, &new)?;
        let (host, bound) = match (moved, held) {
            (Some((host, bound)), _) => (host, bound),
            (None, Some(host)) if !by_act => {
                let bound = self.store.bind(&new, &host)?;
                (host, bound)
            }
            (None, _) => return Ok(()),
        };
        if let Some(entry) = state.hosts.get_mut(&host) {
            entry.instance_uids.remove(&old);
        }
        if Self::take_up(&mut state, &new, &host, bound)? {
            if let Some(entry) = state.hosts.get_mut(&host) {
                entry.instance_uids.insert(new);
            }
        }
        if by_act {
            return Ok(());
        }
        self.save_hosts(state)
    }

    /// Marks `host` as a Gateway, or not; answers whether this Server knows the host. A store that
    /// writes the Hosts by act decides that in the write, from what it holds, so a Host another
    /// instance wrote is known before this one hears of it, and one it no longer holds is not
    /// marked from this instance's copy; this instance then reads the ledger again where it held
    /// no copy of the Host, so it holds the Host as stored. A store that is its only writer is
    /// decided by what this instance holds.
    ///
    /// # Errors
    /// Returns an error when the change cannot be written.
    pub fn set_gateway(&self, host: &str, gateway: bool) -> Result<bool, String> {
        let by_act = self.store.writes_hosts_by_act();
        let mut state = self.state.lock().expect("revocation lock");
        let held = state.hosts.contains_key(host);
        let known = held
            || state
                .issued
                .values()
                .any(|issued| issued.facts.host.as_deref() == Some(host));
        if !by_act && !known {
            return Ok(false);
        }
        state.acted();
        if by_act {
            // The mark and the release of every binding it ends are one write, made only for a
            // host the store knows (SRV-instances-share-one-database §19).
            let known = self.store.write_host_act(&HostAct::Gateway {
                host: host.to_string(),
                gateway,
            })?;
            if !known {
                return Ok(false);
            }
        } else if gateway {
            self.store.unbind_host(host)?;
        }
        if gateway {
            // A Gateway's Host is bound no `instance_uid`: it carries other hosts' Agents
            // (SRV-fleet-record-agents-hosts §16).
            state.owners.retain(|_, owner| owner != host);
            if let Some(entry) = state.hosts.get_mut(host) {
                entry.instance_uids.clear();
            }
        }
        let entry = state.hosts.entry(host.to_string()).or_default();
        entry.gateway = gateway;
        // A Host whose mark is taken away ends with its valid until again
        // (SRV-fleet-record-agents-hosts §15).
        let until = entry.valid_until_ms.unwrap_or(0);
        if !gateway {
            state.earliest_expiry_ms = state.earliest_expiry_ms.min(until);
        }
        if !by_act {
            self.save_hosts(state)?;
        } else if !held {
            drop(state);
            // The copy holds the mark alone; the Host's other fields, its subject that places
            // its Agents among them, are read now, or at the next lease renewal where this fails.
            if let Err(e) = self.reload_ledger() {
                tracing::warn!(error = %e, %host, "cannot read the Host a Gateway's mark wrote");
            }
        }
        Ok(true)
    }

    /// Writes the hosts as `state` holds them, once its lock is released, so no check of the list
    /// waits for the disk. It returns once they, or a later version of them, are written.
    fn save_hosts(&self, mut state: MutexGuard<'_, State>) -> Result<(), String> {
        let (version, hosts) = Self::hosts_changed(&mut state);
        drop(state);
        self.write_hosts(version, &hosts)
    }

    /// Writes the hosts a prune forgot or an approval wrote. The register does not depend on
    /// them, so a failure is logged and left to the next write of the hosts.
    fn write_forgotten(&self, forgotten: Option<HostsVersion>) {
        if let Some((version, hosts)) = forgotten {
            if let Err(e) = self.write_hosts(version, &hosts) {
                tracing::warn!(error = %e, "cannot write the hosts");
            }
        }
    }

    /// Writes an act the register's write or a prune made on the Hosts. They do not depend on it,
    /// so a failure is logged; the next act on the Host carries its valid until forward.
    fn write_act_logged(&self, act: &HostAct) {
        if let Err(e) = self.store.write_host_act(act) {
            tracing::warn!(error = %e, "cannot write the hosts");
        }
    }

    fn hosts_changed(state: &mut State) -> HostsVersion {
        state.hosts_version += 1;
        (state.hosts_version, state.hosts.clone())
    }

    fn write_hosts(&self, version: u64, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
        let mut written = self.hosts_written.lock().expect("hosts lock");
        if *written >= version {
            return Ok(());
        }
        self.store.save_hosts(hosts)?;
        *written = version;
        Ok(())
    }

    /// Every host this Server knows, and how many valid certificates each holds.
    #[must_use]
    pub fn hosts(&self) -> Vec<(String, Host, usize)> {
        let state = self.state.lock().expect("revocation lock");
        let now = self.clock.now_ms();
        let mut names: BTreeSet<String> = state.hosts.keys().cloned().collect();
        names.extend(
            state
                .issued
                .values()
                .filter_map(|issued| issued.facts.host.clone()),
        );
        names
            .into_iter()
            .map(|name| {
                let live = state
                    .issued
                    .values()
                    .filter(|issued| {
                        issued.facts.host.as_ref() == Some(&name) && issued.facts.not_after_ms > now
                    })
                    .count();
                let host = state.hosts.get(&name).cloned().unwrap_or_default();
                (name, host, live)
            })
            .collect()
    }

    /// Every certificate in the register, oldest first.
    #[must_use]
    pub fn issued(&self) -> Vec<Issued> {
        let state = self.state.lock().expect("revocation lock");
        let mut issued: Vec<Issued> = state.issued.values().cloned().collect();
        issued.sort_by_key(|issued| issued.issued_ms);
        issued
    }

    /// Revokes the certificate with `serial` from the CA of `authority` — `client` or
    /// `bootstrap` (SEC-admission-bootstrap-ca-optional §27).
    ///
    /// # Errors
    /// Refuses an authority this Server does not have, a serial that is not hex, a full list, and
    /// a failed write.
    pub fn revoke_certificate(
        &self,
        authority: &str,
        serial: &str,
    ) -> Result<Revocation, RevokeError> {
        let issuers: Vec<String> = self
            .authorities
            .iter()
            .filter(|a| a.role == authority)
            .map(|a| a.subject.clone())
            .collect();
        if issuers.is_empty() {
            let roles: BTreeSet<&str> = self.authorities.iter().map(|a| a.role.as_str()).collect();
            return Err(RevokeError::Invalid(format!(
                "this Server has no {authority:?} CA; name one of {roles:?}"
            )));
        }
        let serial_text = normalize_serial(serial);
        if serial.trim().is_empty() || !serial_text.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(RevokeError::Invalid(format!(
                "the serial {serial:?} is not hexadecimal"
            )));
        }
        // RFC 5280 4.1.2.2: a serial is at most 20 octets. The list every Gateway reads is bounded
        // on that length, so a longer one would push it past what a Gateway accepts and leave
        // every Gateway admitting nobody (Q-2).
        if serial_text.len() > MAX_SERIAL_HEX {
            return Err(RevokeError::Invalid(format!(
                "the serial {serial:?} is longer than the 20 octets a certificate serial may have"
            )));
        }
        self.add(Revoked::Certificate {
            authority: authority.to_string(),
            issuers,
            serial: serial_text,
        })
    }

    /// Adds the entry through the store, which decides from what it holds: another instance may
    /// have added the same revocation, or filled the list, since this one last read it.
    fn add(&self, revoked: Revoked) -> Result<Revocation, RevokeError> {
        let mut state = self.state.lock().expect("revocation lock");
        state.acted();
        let entry = Revocation {
            id: entry_id(&revoked),
            revoked,
            revoked_ms: self.clock.now_ms(),
        };
        let added = match self.store.add_revocation(&entry, MAX_REVOCATIONS) {
            Ok(added) => added,
            Err(error) => {
                return Err(RevokeError::Store {
                    error,
                    attempted: Box::new(entry),
                })
            }
        };
        let (entry, written) = match added {
            Added::Added => (entry, true),
            Added::Present(existing) => (existing, false),
            Added::Widened(wider) => (wider, true),
            Added::Full => return Err(RevokeError::Full),
        };
        // Only a write moves the version: one held already wrote nothing.
        if written {
            state.took_up_own_write(self.store.list_version());
        }
        match state
            .revocations
            .iter_mut()
            .find(|held| held.id == entry.id)
        {
            Some(held) if *held == entry => return Ok(entry),
            Some(held) => *held = entry.clone(),
            None => state.revocations.push(entry.clone()),
        }
        state.revoked = None;
        drop(state);
        self.changes.send_modify(|rev| *rev += 1);
        Ok(entry)
    }

    /// The list, oldest first (SEC-admission-bootstrap-ca-optional §30).
    #[must_use]
    pub fn list(&self) -> Vec<Revocation> {
        self.state
            .lock()
            .expect("revocation lock")
            .revocations
            .clone()
    }

    /// Lifts one revocation; `Ok(false)` for an unknown id
    /// (SEC-admission-bootstrap-ca-optional §30). It takes effect at the next connection and
    /// reopens nothing, so it is not announced.
    ///
    /// # Errors
    /// Returns an error when the store cannot write it.
    pub fn lift(&self, id: &str) -> Result<bool, String> {
        let mut state = self.state.lock().expect("revocation lock");
        state.acted();
        // The store decides: another instance may have added the entry, or lifted it.
        let lifted = self.store.remove_revocation(id)?;
        if lifted {
            state.took_up_own_write(self.store.list_version());
        }
        let before = state.revocations.len();
        state.revocations.retain(|entry| entry.id != id);
        if state.revocations.len() != before {
            state.revoked = None;
        }
        Ok(lifted)
    }

    /// Whether `certificate`, or a certificate it renewed, is revoked
    /// (SEC-admission-bootstrap-ca-optional §28).
    #[must_use]
    pub fn is_certificate_revoked(&self, certificate: &CertId) -> bool {
        self.state
            .lock()
            .expect("revocation lock")
            .revoked()
            .contains(certificate)
    }

    /// Every certificate of the CAs of `role` that is revoked, itself or through a certificate it
    /// renewed, with its chain already resolved: what a Gateway refuses
    /// (SEC-admission-bootstrap-ca-optional §34). A certificate the register never held is on it as
    /// revoked.
    #[must_use]
    pub fn revoked_certificates(&self, role: &str) -> BTreeSet<CertId> {
        let issuers: BTreeSet<&str> = self
            .authorities
            .iter()
            .filter(|authority| authority.role == role)
            .map(|authority| authority.subject.as_str())
            .collect();
        self.state
            .lock()
            .expect("revocation lock")
            .revoked()
            .iter()
            .filter(|id| issuers.contains(id.issuer.as_str()))
            .cloned()
            .collect()
    }

    /// [`revoked_certificates`](Self::revoked_certificates) of `role` and the version of the list
    /// they were read from, both under one lock, so the version never names a list newer than the
    /// one answered with it: what the Gateways' list is served as. The version is `None` where the
    /// store keeps none.
    #[must_use]
    pub fn revoked_certificates_at(&self, role: &str) -> (BTreeSet<CertId>, Option<u64>) {
        let issuers: BTreeSet<&str> = self
            .authorities
            .iter()
            .filter(|authority| authority.role == role)
            .map(|authority| authority.subject.as_str())
            .collect();
        let mut state = self.state.lock().expect("revocation lock");
        let version = state.list_version;
        let revoked = state
            .revoked()
            .iter()
            .filter(|id| issuers.contains(id.issuer.as_str()))
            .cloned()
            .collect();
        (revoked, version)
    }

    /// The list's version as this instance holds it, where the store keeps one.
    #[must_use]
    pub fn list_version(&self) -> Option<u64> {
        self.state.lock().expect("revocation lock").list_version
    }

    /// Whether `host` is marked as a Gateway, and its subject values — what places an Agent that
    /// arrived over it (SRV-fleet-record-agents-hosts §18 and §19). A host the register does not
    /// know is neither a Gateway nor has values.
    #[must_use]
    pub fn placement(&self, host: &str) -> (bool, SubjectValues) {
        self.state
            .lock()
            .expect("revocation lock")
            .hosts
            .get(host)
            .map(|host| (host.gateway, host.subject.clone()))
            .unwrap_or_default()
    }

    /// Whether `host` is marked as a Gateway.
    #[must_use]
    pub fn is_gateway(&self, host: &str) -> bool {
        self.state
            .lock()
            .expect("revocation lock")
            .hosts
            .get(host)
            .is_some_and(|host| host.gateway)
    }

    /// Reads the register and the Hosts again from the store, as another instance may have changed
    /// them, so what this instance admits follows what is stored: an `instance_uid` another
    /// instance bound, released or moved, a Host it marked, and the entries it registered
    /// (SRV-instances-share-one-database §19).
    /// The revocation list is read again too, and announced when it changed, so every
    /// open session checks itself against what is stored
    /// (SEC-admission-bootstrap-ca-optional §32).
    ///
    /// The store is read outside the lock, so no revocation check, `speaks_for` or report waits for
    /// the read, only for the swap. A read that began before an act of this instance's own
    /// committed may not hold it, so it is swapped in only when no such act was counted since it
    /// began, and read again otherwise. After [`RELOAD_SWAPS_REFUSED`] reads refused so, the store
    /// is read once under the lock, so a stream of own acts cannot keep this instance from taking
    /// up the other instances' acts. A store that writes the Hosts whole writes them once the lock
    /// is released; it is the only writer of its ledger, so nothing reloads it. Reloads run one at
    /// a time, so a read is never swapped in over a later one.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read; what is held is then kept.
    pub fn reload_ledger(&self) -> Result<(), String> {
        // It guards no data, so a reload that panicked leaves nothing to distrust: the next one
        // reads again rather than ending every take-up of the other instances' acts.
        let _reloading = self
            .reloading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for _ in 0..RELOAD_SWAPS_REFUSED {
            let began = self.state.lock().expect("revocation lock").acts;
            let fresh = self.read_ledger()?;
            let state = self.state.lock().expect("revocation lock");
            if state.acts == began {
                self.swap(state, fresh);
                return Ok(());
            }
        }
        let state = self.state.lock().expect("revocation lock");
        let fresh = self.read_ledger()?;
        self.swap(state, fresh);
        Ok(())
    }

    /// The state the store holds, its revoked set built, so the first check after the swap does
    /// not build it under the lock, and a copy of its list, which the swap compares with what was
    /// held once the lock is released.
    fn read_ledger(&self) -> Result<(State, Vec<Revocation>), String> {
        let mut fresh = State::loaded(self.store.load()?);
        fresh.revoked();
        let list = fresh.revocations.clone();
        Ok((fresh, list))
    }

    /// Swaps `fresh` in for what `state` holds, and announces the list when it changed from what
    /// was held.
    fn swap(&self, mut state: MutexGuard<'_, State>, (mut fresh, list): (State, Vec<Revocation>)) {
        fresh.hosts_version = state.hosts_version;
        fresh.acts = state.acts;
        fresh.binding = std::mem::take(&mut state.binding);
        fresh.list_version = fresh.list_version.max(state.list_version);
        #[cfg(test)]
        {
            fresh.rebuilds = state.rebuilds;
        }
        let held = std::mem::replace(&mut *state, fresh);
        drop(state);
        let changed = held.revocations != list;
        // What was held is dropped once the lock is released.
        drop(held);
        if changed {
            self.changes.send_modify(|rev| *rev += 1);
        }
    }

    /// Announces every new revocation; an open session checks itself against the list on each.
    #[must_use]
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Drops the register entries that have expired and from which no valid certificate descends,
    /// and the revocations of certificates those entries held (SRV-state-stores-contract-pair §10).
    /// A revoked ancestor of a valid renewal stays, so the renewal stays revoked.
    ///
    /// A Host not marked as a Gateway whose valid until has passed is forgotten, and every
    /// `instance_uid` bound to it released (SRV-fleet-record-agents-hosts §15); what is left of the
    /// hosts is answered for the caller to write once the lock is released.
    fn prune(&self, state: &mut State) -> Result<Option<HostsVersion>, String> {
        let now = self.clock.now_ms();
        if now < state.earliest_expiry_ms {
            return Ok(None);
        }
        let mut needed: BTreeSet<CertId> = BTreeSet::new();
        for issued in state.issued.values() {
            if issued.facts.not_after_ms <= now {
                continue;
            }
            let mut current = Some(&issued.facts.id);
            for _ in 0..=state.issued.len() {
                let Some(id) = current else { break };
                if !needed.insert(id.clone()) {
                    break;
                }
                current = state
                    .issued
                    .get(id)
                    .and_then(|entry| entry.predecessor.as_ref());
            }
        }
        let gone: Vec<CertId> = state
            .issued
            .keys()
            .filter(|id| !needed.contains(*id))
            .cloned()
            .collect();
        // A Host ends when no certificate naming it is valid (SRV-fleet-record-agents-hosts §15):
        // once its valid until has passed nobody can speak as it again, so its bindings guard
        // nothing. A Gateway's Host stays while it is marked, as its certificate may be one an
        // operator provisioned and never presented. A Host written before it had a valid until
        // takes the latest `not_after` the register holds for it, and stays until its next
        // admission when the register holds none.
        let mut latest: BTreeMap<&str, u64> = BTreeMap::new();
        for issued in state.issued.values() {
            if let Some(host) = issued.facts.host.as_deref() {
                let until = latest.entry(host).or_default();
                *until = (*until).max(issued.facts.not_after_ms);
            }
        }
        let mut extended = Vec::new();
        for (name, host) in &mut state.hosts {
            if let Some(until) = latest.get(name.as_str()) {
                if host.extend(*until) {
                    extended.push((name.clone(), *until));
                }
            }
        }
        let ended: BTreeSet<String> = state
            .hosts
            .iter()
            .filter(|(_, host)| !host.gateway && host.valid_until_ms.is_some_and(|t| t <= now))
            .map(|(name, _)| name.clone())
            .collect();
        if !ended.is_empty() {
            // Dropped from memory by what this instance knows; the store forgets each only while
            // what it holds says so. A Host another instance extended stays stored, and this
            // instance speaks for it again from its next read of the ledger.
            state.hosts.retain(|name, _| !ended.contains(name));
            state.owners.retain(|_, owner| !ended.contains(owner));
        }
        let changed = !extended.is_empty() || !ended.is_empty();
        let forgotten = if self.store.writes_hosts_by_act() {
            if !extended.is_empty() {
                self.write_act_logged(&HostAct::Extended(extended));
            }
            if !ended.is_empty() {
                self.write_act_logged(&HostAct::Forgotten {
                    hosts: ended.into_iter().collect(),
                    now_ms: now,
                });
            }
            None
        } else {
            changed.then(|| Self::hosts_changed(state))
        };
        // Kept entries that have expired are revoked ancestors' chains: the next prune is due when
        // the first entry still valid expires, or the first Host's valid until passes.
        state.earliest_expiry_ms = state
            .issued
            .values()
            .map(|issued| issued.facts.not_after_ms)
            .chain(
                state
                    .hosts
                    .values()
                    .filter(|host| !host.gateway)
                    .filter_map(|host| host.valid_until_ms),
            )
            .filter(|not_after| *not_after > now)
            .min()
            .unwrap_or(u64::MAX);
        if gone.is_empty() {
            return Ok(forgotten);
        }
        let mut removed = Vec::with_capacity(gone.len());
        for id in gone {
            if self.store.remove_issued(&id, now)? {
                state.took_up_own_write(self.store.list_version());
                state.remove(&id);
                removed.push(id);
            } else {
                // The store holds a valid renewal of it that this instance never took up: its
                // register is not the stored one, so it holds no version until it reads it again.
                state.list_version = None;
            }
        }
        let gone = removed;
        let dropped: Vec<String> = state
            .revocations
            .iter()
            .filter(|entry| {
                let Revoked::Certificate {
                    issuers, serial, ..
                } = &entry.revoked;
                gone.iter()
                    .any(|id| &id.serial == serial && issuers.contains(&id.issuer))
            })
            .map(|entry| entry.id.clone())
            .collect();
        for id in &dropped {
            if self.store.remove_revocation(id)? {
                state.took_up_own_write(self.store.list_version());
            }
            state.revocations.retain(|entry| &entry.id != id);
            state.revoked = None;
        }
        Ok(forgotten)
    }
}

/// A stable id: the same revocation twice is one entry.
fn entry_id(revoked: &Revoked) -> String {
    let Revoked::Certificate {
        authority, serial, ..
    } = revoked;
    let text = format!("certificate\n{authority}\n{serial}");
    hex::encode(&Sha256::digest(text.as_bytes())[..8])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Manual(AtomicU64);

    impl Clock for Manual {
        fn now_ms(&self) -> u64 {
            self.0.load(Ordering::SeqCst)
        }
    }

    #[derive(Clone, Default)]
    struct Memory(Arc<Mutex<Ledger>>);

    impl LedgerStore for Memory {
        fn read_issued(&self, _: &CertId) -> Result<Option<Issued>, String> {
            Ok(None)
        }
        fn host_holds(&self, _: &str, _: &[String]) -> Result<bool, String> {
            Ok(false)
        }

        fn load(&self) -> Result<Ledger, String> {
            Ok(self.0.lock().expect("lock").clone())
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            let mut ledger = self.0.lock().expect("lock");
            ledger.issued.retain(|i| i.facts.id != issued.facts.id);
            ledger.issued.push(issued.clone());
            Ok(())
        }
        fn remove_issued(&self, id: &CertId, _now_ms: u64) -> Result<bool, String> {
            self.0
                .lock()
                .expect("lock")
                .issued
                .retain(|i| &i.facts.id != id);
            Ok(true)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            Ok(add_to(
                &mut self.0.lock().expect("lock").revocations,
                entry,
                bound,
            ))
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            Ok(remove_from(
                &mut self.0.lock().expect("lock").revocations,
                id,
            ))
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.0.lock().expect("lock").hosts = hosts.clone();
            Ok(())
        }
    }

    const NOW: u64 = 1_000_000_000;
    /// The end of a certificate presented in a test that does not ask when its Host ends.
    const FAR: u64 = u64::MAX;
    const CA: &[u8] = b"fleet client CA";

    fn open(store: &Memory) -> (Revocations, Arc<Manual>) {
        let clock = Arc::new(Manual(AtomicU64::new(NOW)));
        let revocations = Revocations::open(
            Box::new(store.clone()),
            clock.clone(),
            vec![Authority {
                role: "client".into(),
                subject: name_hash(CA),
                name: "CN=fleet client CA".into(),
            }],
        )
        .expect("open");
        (revocations, clock)
    }

    fn id(serial: &str) -> CertId {
        CertId::new(CA, serial)
    }

    fn facts(serial: &str, not_after_ms: u64) -> Facts {
        Facts {
            id: id(serial),
            issuer_name: "CN=fleet client CA".into(),
            subject: "CN=edge-01".into(),
            key_fingerprint: format!("key-{serial}"),
            not_after_ms,
            host: None,
            subject_values: SubjectValues::default(),
        }
    }

    fn on_host(serial: &str, host: &str) -> Facts {
        Facts {
            host: Some(host.to_string()),
            ..facts(serial, NOW + 1_000_000)
        }
    }

    /// A host holds a bounded number of valid certificates, an Agent is spoken for by the host
    /// that first reported it alone, a re-key keeps its host, and a Gateway speaks for any Agent.
    /// Verifies: SEC-admission-bootstrap-ca-optional, Q-2
    #[test]
    fn a_host_is_bounded_and_speaks_only_for_its_own_agents() {
        let store = Memory::default();
        let (revocations, _) = open(&store);
        for serial in ["a1", "a2", "a3"] {
            revocations
                .record(on_host(serial, "h1"), &[1; 16], None)
                .expect("within the bound");
        }
        assert!(
            revocations
                .record(on_host("a4", "h1"), &[1; 16], None)
                .is_err(),
            "a fourth valid certificate for one host"
        );
        revocations
            .record(on_host("b1", "h2"), &[2; 16], None)
            .expect("another host");

        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("first report binds");
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("its own Agent");
        assert!(
            revocations
                .check_report("h2", &SubjectValues::default(), FAR, &[1; 16])
                .is_err(),
            "another host spoke for h1's Agent"
        );
        revocations.rebind(&[1; 16], &[3; 16]).expect("rebind");
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[3; 16])
            .expect("the re-keyed Agent");
        assert!(revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[3; 16])
            .is_err());
        revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[1; 16])
            .expect("the old identity is free");

        assert!(!revocations.set_gateway("unknown", true).expect("set"));
        assert!(revocations.set_gateway("h2", true).expect("set"));
        revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[3; 16])
            .expect("a Gateway speaks for any Agent");

        // The bindings survive a restart.
        let (reopened, _) = open(&store);
        assert!(reopened
            .check_report("h3", &SubjectValues::default(), FAR, &[3; 16])
            .is_err());
        reopened
            .check_report("h2", &SubjectValues::default(), FAR, &[9; 16])
            .expect("still a Gateway");
    }

    /// A host speaks for the `instance_uid`s that reported with its certificate, a host the
    /// register does not know for none, and a Gateway for any Agent.
    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn a_host_speaks_for_the_agents_bound_to_it_and_a_gateway_for_any() {
        let (revocations, _) = open(&Memory::default());
        revocations
            .record(on_host("a1", "h1"), &[1; 16], None)
            .expect("record");
        revocations
            .record(on_host("b1", "h2"), &[2; 16], None)
            .expect("record");
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents(BTreeSet::new()),
            "nothing reported yet"
        );
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("binds");
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[3; 16])
            .expect("binds");
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents([hex::encode([1; 16]), hex::encode([3; 16])].into())
        );
        assert_eq!(
            revocations.speaks_for("unknown"),
            SpeaksFor::Agents(BTreeSet::new())
        );
        assert!(revocations.set_gateway("h2", true).expect("mark"));
        assert_eq!(revocations.speaks_for("h2"), SpeaksFor::Any);
        revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[1; 16])
            .expect("a Gateway reports for h1's Agent");
        assert_eq!(
            revocations.speaks_for("h2"),
            SpeaksFor::Any,
            "a Gateway binds nothing"
        );
    }

    /// A Host whose only certificate has expired ends at the next prune, a bound Agent or not, and
    /// its `instance_uid`s can be bound by another host; a marked Gateway keeps its Host and its
    /// mark, since its certificate may be one the register never held, and one whose mark was
    /// taken away ends like any other.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_host_whose_last_certificate_has_expired_ends_with_its_bindings() {
        let store = Memory::default();
        let (revocations, clock) = open(&store);
        let soon = |serial: &str, host: &str| Facts {
            host: Some(host.to_string()),
            ..facts(serial, NOW + 1_000)
        };
        revocations
            .record(soon("a1", "gw"), &[1; 16], None)
            .expect("record");
        revocations
            .record(soon("b2", "h1"), &[2; 16], None)
            .expect("record");
        revocations
            .record(soon("e5", "old"), &[4; 16], None)
            .expect("record");
        revocations
            .record(on_host("c3", "h2"), &[3; 16], None)
            .expect("record");
        assert!(revocations.set_gateway("gw", true).expect("mark"));
        assert!(revocations.set_gateway("old", true).expect("mark"));
        assert!(revocations.set_gateway("old", false).expect("unmark"));
        // h1 reports with the certificate it was issued, so nothing moves its end.
        revocations
            .check_report("h1", &SubjectValues::default(), NOW + 1_000, &[2; 16])
            .expect("binds");
        revocations
            .check_report("gw", &SubjectValues::default(), NOW + 1_000, &[7; 16])
            .expect("a Gateway binds nothing");
        assert!(
            revocations
                .check_report("h2", &SubjectValues::default(), FAR, &[2; 16])
                .is_err(),
            "h1's Agent is h1's while h1 holds a valid certificate"
        );

        clock.0.fetch_add(1_000, Ordering::SeqCst);
        revocations
            .record(on_host("d4", "h2"), &[3; 16], None)
            .expect("a record prunes");
        let names: Vec<String> = revocations
            .hosts()
            .into_iter()
            .map(|(name, ..)| name)
            .collect();
        assert_eq!(names, ["gw", "h2"], "h1 and old end");
        assert!(revocations.is_gateway("gw"), "the Gateway keeps its mark");
        assert_eq!(
            store
                .0
                .lock()
                .expect("lock")
                .hosts
                .keys()
                .collect::<Vec<_>>(),
            // h2 holds a valid certificate, and its approval wrote it
            // (SRV-fleet-record-agents-hosts §15).
            ["gw", "h2"],
            "the ending is written"
        );
        revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[2; 16])
            .expect("h1's Agent is released, and another host binds it");
        assert_eq!(
            revocations.speaks_for("h2"),
            SpeaksFor::Agents(["02".repeat(16)].into_iter().collect())
        );
    }

    /// A Host whose certificate an operator provisioned is not in the register, but whose
    /// presented certificate is still valid, keeps its bindings past every register entry's end;
    /// it ends once the presented certificate has.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_host_with_a_valid_presented_certificate_keeps_its_bindings() {
        let store = Memory::default();
        let (revocations, clock) = open(&store);
        revocations
            .check_report("p1", &SubjectValues::default(), NOW + 5_000, &[5; 16])
            .expect("a provisioned certificate binds");
        revocations
            .record(
                Facts {
                    host: Some("other".into()),
                    ..facts("a1", NOW + 1_000)
                },
                &[1; 16],
                None,
            )
            .expect("record");
        clock.0.fetch_add(2_000, Ordering::SeqCst);
        revocations
            .record(on_host("b2", "h2"), &[2; 16], None)
            .expect("a record prunes");
        assert!(
            revocations
                .check_report("h2", &SubjectValues::default(), FAR, &[5; 16])
                .is_err(),
            "p1's Agent stays p1's"
        );
        assert_eq!(
            store.0.lock().expect("lock").hosts["p1"].valid_until_ms,
            Some(NOW + 5_000)
        );

        clock.0.fetch_add(3_000, Ordering::SeqCst);
        revocations
            .record(on_host("c3", "h3"), &[3; 16], None)
            .expect("a record prunes");
        assert!(!store.0.lock().expect("lock").hosts.contains_key("p1"));
        revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[5; 16])
            .expect("released with its Host");
    }

    /// Every issuance and every admission moves a Host's valid until forward, never back.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_hosts_valid_until_only_moves_forward() {
        let store = Memory::default();
        let (revocations, _) = open(&store);
        let until = |store: &Memory| store.0.lock().expect("lock").hosts["h1"].valid_until_ms;
        revocations
            .record(on_host("a1", "h1"), &[1; 16], None)
            .expect("approved");
        assert_eq!(until(&store), Some(NOW + 1_000_000));
        revocations
            .record(
                Facts {
                    host: Some("h1".into()),
                    ..facts("a2", NOW + 2_000_000)
                },
                &[1; 16],
                Some(id("a1")),
            )
            .expect("renewed");
        assert_eq!(until(&store), Some(NOW + 2_000_000), "an issuance moves it");
        revocations
            .check_report("h1", &SubjectValues::default(), NOW + 3_000_000, &[1; 16])
            .expect("admitted");
        assert_eq!(
            until(&store),
            Some(NOW + 3_000_000),
            "an admission moves it"
        );
        revocations
            .check_report("h1", &SubjectValues::default(), NOW + 500, &[1; 16])
            .expect("admitted");
        assert_eq!(until(&store), Some(NOW + 3_000_000), "never back");
    }

    /// A Host written before it had a valid until takes the latest `not_after` the register holds
    /// for it, and stays until its next admission when the register holds none.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_host_written_before_its_valid_until_takes_the_registers() {
        let store = Memory::default();
        {
            let mut ledger = store.0.lock().expect("lock");
            let legacy = |uid: &str| Host {
                instance_uids: [uid.to_string()].into_iter().collect(),
                ..Host::default()
            };
            ledger.hosts.insert("registered".into(), legacy("01"));
            ledger.hosts.insert("unknown".into(), legacy("02"));
            ledger.issued.push(Issued {
                facts: on_host("a1", "registered"),
                instance_uid: "01".into(),
                predecessor: None,
                issued_ms: NOW,
            });
        }
        let (revocations, clock) = open(&store);
        assert_eq!(
            store.0.lock().expect("lock").hosts["registered"].valid_until_ms,
            Some(NOW + 1_000_000),
            "the register's not_after, written"
        );
        clock.0.fetch_add(1_000_000, Ordering::SeqCst);
        revocations
            .record(on_host("b2", "h2"), &[3; 16], None)
            .expect("a record prunes");
        let hosts = store.0.lock().expect("lock").hosts.clone();
        assert!(
            !hosts.contains_key("registered"),
            "ended with its certificate"
        );
        assert_eq!(
            hosts["unknown"].valid_until_ms, None,
            "stays until its next admission"
        );
        revocations
            .check_report(
                "unknown",
                &SubjectValues::default(),
                NOW + 2_000_000,
                &[2; 16],
            )
            .expect("admitted");
        assert_eq!(
            store.0.lock().expect("lock").hosts["unknown"].valid_until_ms,
            Some(NOW + 2_000_000)
        );
    }

    /// Forgetting an Agent releases its binding.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_released_instance_uid_can_be_bound_by_another_host() {
        let store = Memory::default();
        let (revocations, _) = open(&store);
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("binds");
        revocations.release(&[1; 16]).expect("released");
        assert!(store.0.lock().expect("lock").hosts["h1"]
            .instance_uids
            .is_empty());
        revocations
            .check_report("h2", &SubjectValues::default(), FAR, &[1; 16])
            .expect("another host binds it");
        revocations
            .release(&[9; 16])
            .expect("an unbound instance_uid releases nothing");
    }

    /// The issuance that mints a host id — an approval — writes the Host before its first report,
    /// with the certificate's subject values and the time; a renewal writes none, and a report
    /// does not overwrite what the approval wrote.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn an_approval_writes_the_host_before_its_first_report() {
        let store = Memory::default();
        let (revocations, _) = open(&store);
        let subject = SubjectValues {
            organization: "Kunde GmbH".into(),
            organizational_unit: "Wien".into(),
            ..SubjectValues::default()
        };
        revocations
            .record(
                Facts {
                    subject_values: subject.clone(),
                    ..on_host("a1", "h1")
                },
                &[1; 16],
                None,
            )
            .expect("approved");
        let written = store.0.lock().expect("lock").hosts.clone();
        let host = written.get("h1").expect("the Host is written");
        assert_eq!(host.subject, subject);
        assert_eq!(host.approved_ms, Some(NOW));
        assert!(host.instance_uids.is_empty(), "nothing reported yet");
        assert_eq!(revocations.placement("h1"), (false, subject.clone()));

        revocations
            .record(on_host("a2", "h9"), &[1; 16], Some(id("a1")))
            .expect("a renewal");
        assert!(
            !store.0.lock().expect("lock").hosts.contains_key("h9"),
            "a renewal mints no Host"
        );

        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("its first report");
        let host = store.0.lock().expect("lock").hosts["h1"].clone();
        assert_eq!(host.subject, subject, "the approval's values stay");
        assert_eq!(host.instance_uids.len(), 1);
    }

    /// A certificate an operator provisioned with a host id makes its Host at its first report,
    /// with the values of the certificate it presented.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_provisioned_certificate_makes_its_host_at_its_first_report() {
        let store = Memory::default();
        let (revocations, _) = open(&store);
        let subject = SubjectValues {
            country: "AT".into(),
            ..SubjectValues::default()
        };
        revocations
            .check_report("p1", &subject, FAR, &[5; 16])
            .expect("binds");
        let host = store.0.lock().expect("lock").hosts["p1"].clone();
        assert_eq!(host.subject, subject);
        assert_eq!(host.approved_ms, None, "no approval made it");
    }

    /// A store whose host writes fail.
    #[derive(Clone, Default)]
    struct NoHosts(Memory);

    impl LedgerStore for NoHosts {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.0.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.0.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            self.0.load()
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.0.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.0.remove_issued(id, now_ms)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.0.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.0.remove_revocation(id)
        }
        fn save_hosts(&self, _: &BTreeMap<String, Host>) -> Result<(), String> {
            Err("the disk is full".into())
        }
    }

    /// A store whose host writes fail while `failing` is set.
    #[derive(Clone, Default)]
    struct FailingHosts {
        inner: Memory,
        failing: Arc<std::sync::atomic::AtomicBool>,
    }

    impl LedgerStore for FailingHosts {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.inner.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.inner.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            self.inner.load()
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.inner.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.inner.remove_issued(id, now_ms)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.inner.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.inner.remove_revocation(id)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            if self.failing.load(Ordering::SeqCst) {
                return Err("the disk is full".into());
            }
            self.inner.save_hosts(hosts)
        }
    }

    /// An approval whose Host cannot be written is not refused: the certificate is recorded, the
    /// Host is known with the approval's values, and it reaches the store with the next host
    /// write — here its first report.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn an_approval_whose_host_cannot_be_written_is_not_refused() {
        let store = FailingHosts::default();
        store.failing.store(true, Ordering::SeqCst);
        let revocations = Revocations::open(
            Box::new(store.clone()),
            Arc::new(Manual(AtomicU64::new(NOW))),
            Vec::new(),
        )
        .expect("open");
        let subject = SubjectValues {
            organization: "Kunde GmbH".into(),
            ..SubjectValues::default()
        };
        revocations
            .record(
                Facts {
                    subject_values: subject.clone(),
                    ..on_host("a1", "h1")
                },
                &[1; 16],
                None,
            )
            .expect("approved all the same");
        assert_eq!(store.inner.0.lock().expect("lock").issued.len(), 1);
        assert!(
            !store.inner.0.lock().expect("lock").hosts.contains_key("h1"),
            "the Host write failed"
        );
        assert_eq!(revocations.placement("h1"), (false, subject.clone()));

        store.failing.store(false, Ordering::SeqCst);
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("its first report");
        let host = store.inner.0.lock().expect("lock").hosts["h1"].clone();
        assert_eq!(
            host.subject, subject,
            "the approval's values reach the store"
        );
        assert_eq!(host.approved_ms, Some(NOW));
    }

    /// A host the prune forgets but cannot write fails neither an issuance nor a start.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_failed_write_of_forgotten_hosts_fails_no_issuance_or_start() {
        let memory = Memory::default();
        // Its valid until is its certificate's end: a Host without one and without a register
        // entry would stay until its next admission (SRV-fleet-record-agents-hosts §15).
        memory.0.lock().expect("lock").hosts = BTreeMap::from([(
            "old".to_string(),
            Host {
                valid_until_ms: Some(NOW - 1),
                ..Host::default()
            },
        )]);
        memory
            .put_issued(&Issued {
                facts: Facts {
                    host: Some("old".into()),
                    ..facts("a1", NOW - 1)
                },
                instance_uid: hex::encode([1; 16]),
                predecessor: None,
                issued_ms: 0,
            })
            .expect("seed");
        let clock = Arc::new(Manual(AtomicU64::new(NOW - 10)));
        let open_at = |clock: Arc<Manual>| {
            Revocations::open(Box::new(NoHosts(memory.clone())), clock, Vec::new())
        };
        let revocations = open_at(clock.clone()).expect("open");
        clock.0.store(NOW, Ordering::SeqCst);
        revocations
            .record(on_host("b2", "h1"), &[2; 16], None)
            .expect("issued all the same");
        let names: Vec<String> = revocations.hosts().into_iter().map(|(n, ..)| n).collect();
        assert_eq!(names, ["h1"], "old is forgotten");

        assert!(
            memory.0.lock().expect("lock").hosts.contains_key("old"),
            "the write failed"
        );
        // Started once b2 has expired too, the Server prunes as it opens.
        clock.0.store(NOW + 1_000_000, Ordering::SeqCst);
        let reopened = open_at(clock).expect("the Server starts");
        assert!(!reopened.hosts().iter().any(|(n, ..)| n == "old"));
    }

    /// A store whose host writes wait for a go-ahead.
    struct Held {
        inner: Memory,
        writing: std::sync::mpsc::SyncSender<()>,
        go: Mutex<std::sync::mpsc::Receiver<()>>,
    }

    impl LedgerStore for Held {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.inner.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.inner.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            self.inner.load()
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.inner.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.inner.remove_issued(id, now_ms)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.inner.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.inner.remove_revocation(id)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.writing.send(()).map_err(|e| e.to_string())?;
            self.go
                .lock()
                .expect("lock")
                .recv_timeout(std::time::Duration::from_secs(5))
                .map_err(|_| "held past the test's patience".to_string())?;
            self.inner.save_hosts(hosts)
        }
    }

    /// A revocation check does not wait for the host register to reach the disk.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_check_does_not_wait_for_a_host_write() {
        let (writing, written) = std::sync::mpsc::sync_channel(1);
        let (go, held) = std::sync::mpsc::channel();
        let revocations = Arc::new(
            Revocations::open(
                Box::new(Held {
                    inner: Memory::default(),
                    writing,
                    go: Mutex::new(held),
                }),
                Arc::new(Manual(AtomicU64::new(NOW))),
                Vec::new(),
            )
            .expect("open"),
        );
        let reporter = {
            let revocations = revocations.clone();
            std::thread::spawn(move || {
                revocations.check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            })
        };
        written.recv().expect("the binding is being written");
        assert!(!revocations.is_certificate_revoked(&id("a1")));
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents([hex::encode([1; 16])].into())
        );
        go.send(()).expect("go");
        reporter
            .join()
            .expect("reporter")
            .expect("the binding is written");
    }

    /// A revocation check does not wait for the hosts a prune forgot to reach the disk.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_check_does_not_wait_for_a_prune_to_write_the_hosts() {
        let memory = Memory::default();
        memory.0.lock().expect("lock").hosts =
            BTreeMap::from([("old".to_string(), Host::default())]);
        memory
            .put_issued(&Issued {
                facts: Facts {
                    host: Some("old".into()),
                    ..facts("a1", NOW - 1)
                },
                instance_uid: hex::encode([1; 16]),
                predecessor: None,
                issued_ms: 0,
            })
            .expect("seed");
        let (writing, written) = std::sync::mpsc::sync_channel(1);
        let (go, held) = std::sync::mpsc::channel();
        let clock = Arc::new(Manual(AtomicU64::new(NOW - 10)));
        let revocations = Arc::new(
            Revocations::open(
                Box::new(Held {
                    inner: memory.clone(),
                    writing,
                    go: Mutex::new(held),
                }),
                clock.clone(),
                Vec::new(),
            )
            .expect("open"),
        );
        clock.0.store(NOW, Ordering::SeqCst);
        let issuer = {
            let revocations = revocations.clone();
            std::thread::spawn(move || revocations.record(on_host("b2", "h1"), &[2; 16], None))
        };
        written
            .recv()
            .expect("the forgotten hosts are being written");
        assert!(!revocations.is_certificate_revoked(&id("b2")));
        go.send(()).expect("go");
        issuer.join().expect("issuer").expect("issued");
        assert!(!memory.0.lock().expect("lock").hosts.contains_key("old"));
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_revocation_follows_every_renewal() {
        let (revocations, _) = open(&Memory::default());
        let far = NOW + 1_000_000;
        revocations
            .record(facts("a1", far), &[1; 16], None)
            .expect("record");
        revocations
            .record(facts("b2", far), &[1; 16], Some(id("a1")))
            .expect("record");
        revocations
            .record(facts("c3", far), &[1; 16], Some(id("b2")))
            .expect("record");
        revocations
            .record(facts("d4", far), &[2; 16], None)
            .expect("record");

        revocations
            .revoke_certificate("client", "00:A1")
            .expect("revoke");
        assert!(revocations.is_certificate_revoked(&id("a1")));
        assert!(
            revocations.is_certificate_revoked(&id("c3")),
            "a renewal escaped the revocation of its ancestor"
        );
        assert!(!revocations.is_certificate_revoked(&id("d4")));
        assert!(matches!(
            revocations.revoke_certificate("bootstrap", "01"),
            Err(RevokeError::Invalid(_))
        ));
    }

    /// An approval whose request came with a revoked bootstrap certificate registers nothing: the
    /// list wins over the approval (SEC-admission-bootstrap-ca-optional §28).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_approval_of_a_revoked_bootstrap_certificate_registers_nothing() {
        let store = Memory::default();
        let (revocations, _) = open(&store);
        revocations
            .record(facts("a1", FAR), &[1; 16], None)
            .expect("record");
        revocations
            .revoke_certificate("client", "00:A1")
            .expect("revoke");
        assert_eq!(
            revocations.prepare_approved(on_host("e5", "h5"), &[5; 16], Some(&id("a1"))),
            Err(BOOTSTRAP_REVOKED.to_string())
        );
        let prepared = revocations
            .prepare_approved(on_host("e7", "h7"), &[7; 16], Some(&id("d4")))
            .expect("prepared before the revocation");
        revocations
            .revoke_certificate("client", "00:D4")
            .expect("revoke");
        assert_eq!(
            revocations.register_approved(&prepared),
            Err(BOOTSTRAP_REVOKED.to_string()),
            "a revocation between the preparation and the write wins"
        );
        assert!(
            revocations.issued_entry(&id("e5")).is_none()
                && revocations.issued_entry(&id("e7")).is_none(),
            "nothing registered"
        );
        let approved = revocations
            .prepare_approved(on_host("e6", "h6"), &[6; 16], Some(&id("f8")))
            .expect("a bootstrap certificate the list does not name");
        assert!(
            revocations.issued_entry(&id("e6")).is_none(),
            "prepared, not registered"
        );
        revocations.register_approved(&approved).expect("register");
        assert!(revocations.issued_entry(&id("e6")).is_some());
        assert!(revocations.hosts().iter().any(|(host, _, _)| host == "h6"));
    }

    /// What SEC-admission-bootstrap-ca-optional §28 answers for `id`, worked out from the list and
    /// the register as they are listed: named on the list, itself or a predecessor in its register
    /// chain.
    fn expected_revoked(revocations: &Revocations, id: &CertId) -> bool {
        let named: BTreeSet<CertId> = revocations
            .list()
            .iter()
            .flat_map(|entry| {
                let Revoked::Certificate {
                    issuers, serial, ..
                } = &entry.revoked;
                issuers.iter().map(|issuer| CertId {
                    issuer: issuer.clone(),
                    serial: serial.clone(),
                })
            })
            .collect();
        let register: BTreeMap<CertId, Issued> = revocations
            .issued()
            .into_iter()
            .map(|issued| (issued.facts.id.clone(), issued))
            .collect();
        let mut current = Some(id.clone());
        while let Some(id) = current {
            if named.contains(&id) {
                return true;
            }
            current = register.get(&id).and_then(|i| i.predecessor.clone());
        }
        false
    }

    fn assert_answers(revocations: &Revocations, when: &str) {
        let ids: Vec<CertId> = ["a1", "b2", "c3", "d4", "e5", "f6", "ff", "99"]
            .into_iter()
            .map(id)
            .collect();
        for id in &ids {
            assert_eq!(
                revocations.is_certificate_revoked(id),
                expected_revoked(revocations, id),
                "{} {when}",
                id.serial
            );
        }
        let gateway: BTreeSet<CertId> = ids
            .iter()
            .filter(|id| {
                expected_revoked(revocations, id)
                    && (revocations.issued_entry(id).is_some()
                        || revocations.list().iter().any(|entry| {
                            matches!(&entry.revoked, Revoked::Certificate { serial, .. }
                                if *serial == id.serial)
                        }))
            })
            .cloned()
            .collect();
        assert_eq!(
            revocations.revoked_certificates("client"),
            gateway,
            "the Gateways' list {when}"
        );
    }

    /// The answer for every certificate follows the list and the register through revocations,
    /// renewals, lifts, an expiry and a restart.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_revocation_answers_the_same_through_every_change() {
        let store = Memory::default();
        let (revocations, clock) = open(&store);
        let far = NOW + 1_000_000;
        revocations
            .record(facts("a1", NOW + 1_000), &[1; 16], None)
            .expect("record");
        revocations
            .record(facts("b2", far), &[1; 16], Some(id("a1")))
            .expect("record");
        revocations
            .record(facts("d4", NOW + 1_000), &[2; 16], None)
            .expect("record");
        assert_answers(&revocations, "before any revocation");
        revocations
            .revoke_certificate("client", "a1")
            .expect("revoke");
        assert_answers(&revocations, "after a1 is revoked");
        revocations
            .record(facts("c3", far), &[1; 16], Some(id("b2")))
            .expect("a renewal of a revoked chain");
        assert_answers(&revocations, "after b2 is renewed");
        revocations
            .revoke_certificate("client", "ff")
            .expect("one the register never held");
        revocations
            .record(facts("f6", far), &[3; 16], Some(id("ff")))
            .expect("a renewal of a provisioned certificate");
        assert_answers(&revocations, "after ff is revoked and renewed");
        revocations
            .revoke_certificate("client", "d4")
            .expect("revoke");
        assert_answers(&revocations, "after d4 is revoked");
        let a1 = revocations.list()[0].id.clone();
        assert!(revocations.lift(&a1).expect("lift"));
        assert_answers(&revocations, "after a1 is lifted");
        revocations
            .revoke_certificate("client", "a1")
            .expect("revoke");
        clock.0.fetch_add(1_000, Ordering::SeqCst);
        revocations
            .record(facts("e5", far), &[4; 16], None)
            .expect("a record prunes");
        assert!(revocations.issued_entry(&id("d4")).is_none(), "d4 expired");
        assert_answers(&revocations, "after d4 expired");
        drop(revocations);
        let (reopened, _) = open(&store);
        assert_answers(&reopened, "after a restart");
    }

    /// Checking a certificate does not build the revoked set again: it is built when the list
    /// changes, however many sessions check themselves against it.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_check_does_not_rebuild_the_revoked_set() {
        let (revocations, _) = open(&Memory::default());
        let far = NOW + 1_000_000;
        revocations
            .record(facts("a1", far), &[1; 16], None)
            .expect("record");
        revocations
            .record(facts("b2", far), &[1; 16], Some(id("a1")))
            .expect("record");
        revocations
            .revoke_certificate("client", "a1")
            .expect("revoke");
        let rebuilds = || revocations.state.lock().expect("lock").rebuilds;
        let before = rebuilds();
        for _ in 0..1_000 {
            assert!(revocations.is_certificate_revoked(&id("b2")));
            assert!(!revocations.is_certificate_revoked(&id("cc")));
        }
        let _ = revocations.revoked_certificates("client");
        assert!(
            rebuilds() - before <= 1,
            "{} rebuilds for 2 001 checks",
            rebuilds() - before
        );
    }

    /// The revoked ancestor of a valid renewal outlives its own expiry, and so does every link
    /// between them.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_renewal_stays_revoked_after_its_revoked_ancestor_expires() {
        let (revocations, clock) = open(&Memory::default());
        revocations
            .record(facts("a1", NOW + 1_000), &[1; 16], None)
            .expect("record");
        revocations
            .record(facts("b2", NOW + 2_000), &[1; 16], Some(id("a1")))
            .expect("record");
        revocations
            .record(facts("c3", NOW + 9_000), &[1; 16], Some(id("b2")))
            .expect("record");
        revocations
            .revoke_certificate("client", "a1")
            .expect("revoke");
        clock.0.fetch_add(5_000, Ordering::SeqCst);
        revocations
            .record(facts("e5", NOW + 9_000), &[3; 16], None)
            .expect("a record prunes");
        assert!(
            revocations.is_certificate_revoked(&id("c3")),
            "c3 escaped once a1 and b2 expired"
        );
        assert_eq!(revocations.list().len(), 1);
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn the_list_survives_a_restart_and_can_be_lifted() {
        let store = Memory::default();
        {
            let (revocations, _) = open(&store);
            revocations
                .revoke_certificate("client", "ff")
                .expect("revoke");
        }
        let (revocations, _) = open(&store);
        let listed = revocations.list();
        assert_eq!(listed.len(), 1);
        assert!(revocations.is_certificate_revoked(&id("ff")));
        assert!(revocations.lift(&listed[0].id).expect("lift"));
        assert!(
            !revocations.lift(&listed[0].id).expect("lift"),
            "already gone"
        );
        let (reopened, _) = open(&store);
        assert!(reopened.list().is_empty());
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional, Q-2
    #[test]
    fn the_list_and_the_register_are_bounded() {
        let store = Memory::default();
        store.0.lock().expect("lock").revocations = (0..MAX_REVOCATIONS)
            .map(|n| Revocation {
                id: n.to_string(),
                revoked: Revoked::Certificate {
                    authority: "client".into(),
                    issuers: vec![name_hash(CA)],
                    serial: format!("{n:x}"),
                },
                revoked_ms: NOW,
            })
            .collect();
        let (revocations, _) = open(&store);
        assert_eq!(
            revocations.revoke_certificate("client", "abcdef0123"),
            Err(RevokeError::Full)
        );

        let (revocations, _) = open(&Memory::default());
        let far = NOW + 1_000_000;
        revocations
            .record(facts("1", far), &[1; 16], None)
            .expect("record");
        // Renewing the renewals does not escape the bound: it is the chain's, not each link's.
        let mut previous = id("1");
        for n in 1..MAX_DESCENDANTS_PER_ROOT {
            let serial = format!("{:x}", n + 16);
            revocations
                .record(facts(&serial, far), &[1; 16], Some(previous.clone()))
                .expect("record");
            if n % 2 == 0 {
                previous = id(&serial);
            }
        }
        assert!(
            revocations
                .record(facts("ffffff", far), &[1; 16], Some(previous))
                .is_err(),
            "one chain filled the register"
        );
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_expired_register_entry_is_dropped_with_its_revocation() {
        let (revocations, clock) = open(&Memory::default());
        revocations
            .record(facts("a1", NOW + 1_000), &[1; 16], None)
            .expect("record");
        revocations
            .revoke_certificate("client", "a1")
            .expect("revoke");
        revocations
            .revoke_certificate("client", "bb")
            .expect("one the register never held");
        clock.0.fetch_add(1_000, Ordering::SeqCst);
        revocations
            .record(facts("cc", NOW + 9_000), &[2; 16], None)
            .expect("a record prunes");
        assert_eq!(revocations.issued().len(), 1);
        let left = revocations.list();
        assert_eq!(left.len(), 1);
        assert!(matches!(&left[0].revoked, Revoked::Certificate { serial, .. } if serial == "bb"));
    }

    /// A serial longer than RFC 5280's 20 octets is refused, so the list every Gateway reads stays
    /// within what a Gateway accepts; 20 octets, leading zeros and separators aside, are taken.
    /// Verifies: Q-2
    #[test]
    fn a_serial_longer_than_twenty_octets_is_refused() {
        let (revocations, _) = open(&Memory::default());
        assert!(matches!(
            revocations.revoke_certificate("client", &"ab".repeat(21)),
            Err(RevokeError::Invalid(_))
        ));
        revocations
            .revoke_certificate("client", &format!("00:{}", "ab".repeat(20)))
            .expect("20 octets");
    }

    #[test]
    fn a_serial_that_is_not_hex_is_refused() {
        let (revocations, _) = open(&Memory::default());
        assert!(matches!(
            revocations.revoke_certificate("client", "xyz"),
            Err(RevokeError::Invalid(_))
        ));
    }

    /// A reload finds every chain's root from its links, whatever order the entries load in.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_reload_keeps_each_chain_under_its_root() {
        let store = Memory::default();
        let far = NOW + 1_000_000;
        {
            let (revocations, clock) = open(&store);
            revocations
                .record(facts("a1", far), &[1; 16], None)
                .expect("record");
            // A clock that stepped back: the renewal sorts before its predecessor.
            clock.0.fetch_sub(10, Ordering::SeqCst);
            revocations
                .record(facts("b2", far), &[1; 16], Some(id("a1")))
                .expect("record");
        }
        let (revocations, _) = open(&store);
        let state = revocations.state.lock().expect("lock");
        assert_eq!(state.roots.get(&id("b2")), Some(&id("a1")));
        assert_eq!(state.descendants.get(&id("a1")), Some(&2));
    }

    /// The patience of a test that waits on another thread.
    const PATIENCE: std::time::Duration = std::time::Duration::from_secs(5);

    /// What an armed read says when it has begun, and what it waits on to answer.
    type Hold = (
        std::sync::mpsc::SyncSender<()>,
        std::sync::mpsc::Receiver<()>,
    );

    /// A store in memory that writes each act on the Hosts and each binding as the PostgreSQL
    /// store does, as one write on the rows it names, under the state lock; the shape of the only
    /// store an instance reloads.
    #[derive(Clone, Default)]
    struct ByAct(Memory);

    impl ByAct {
        fn bound(hosts: &mut BTreeMap<String, Host>, uid: &str, host: &str) -> Bound {
            if let Some((other, _)) = hosts
                .iter()
                .find(|(name, entry)| *name != host && entry.instance_uids.contains(uid))
            {
                return Bound::Taken(other.clone());
            }
            let entry = hosts.entry(host.to_string()).or_default();
            if entry.gateway {
                return Bound::Gateway;
            }
            entry.instance_uids.insert(uid.to_string());
            Bound::Bound
        }

        fn row(entry: &Host) -> Host {
            Host {
                instance_uids: BTreeSet::new(),
                ..entry.clone()
            }
        }
    }

    impl LedgerStore for ByAct {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.0.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.0.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            self.0.load()
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.0.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.0.remove_issued(id, now_ms)
        }
        fn register_minting(
            &self,
            issued: &Issued,
            _: &RegisterBounds,
            mint: Option<(&str, &Host)>,
            _: Option<&CertId>,
        ) -> Result<Registered, String> {
            self.0.put_issued(issued)?;
            if let Some((host, entry)) = mint {
                let mut ledger = self.0 .0.lock().expect("lock");
                ledger
                    .hosts
                    .entry(host.to_string())
                    .or_insert_with(|| Self::row(entry));
            }
            Ok(Registered::Registered)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.0.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.0.remove_revocation(id)
        }
        fn bind(&self, instance_uid: &str, host: &str) -> Result<Bound, String> {
            let mut ledger = self.0 .0.lock().expect("lock");
            Ok(Self::bound(&mut ledger.hosts, instance_uid, host))
        }
        fn bind_seen(&self, instance_uid: &str, host: &str, row: &Host) -> Result<Bound, String> {
            let mut ledger = self.0 .0.lock().expect("lock");
            ledger
                .hosts
                .entry(host.to_string())
                .or_insert_with(|| Self::row(row));
            Ok(Self::bound(&mut ledger.hosts, instance_uid, host))
        }
        fn unbind(&self, instance_uid: &str) -> Result<Option<String>, String> {
            let mut ledger = self.0 .0.lock().expect("lock");
            Ok(ledger.hosts.iter_mut().find_map(|(name, entry)| {
                entry
                    .instance_uids
                    .remove(instance_uid)
                    .then(|| name.clone())
            }))
        }
        fn writes_hosts_by_act(&self) -> bool {
            true
        }
        fn write_host_act(&self, act: &HostAct) -> Result<bool, String> {
            let ledger = &mut *self.0 .0.lock().expect("lock");
            let named = |host: &str| {
                ledger
                    .issued
                    .iter()
                    .any(|issued| issued.facts.host.as_deref() == Some(host))
            };
            if let HostAct::Gateway { host, .. } = act {
                if !ledger.hosts.contains_key(host) && !named(host) {
                    return Ok(false);
                }
            }
            let hosts = &mut ledger.hosts;
            match act {
                HostAct::Seen { host, entry } => match hosts.get_mut(host) {
                    Some(held) => {
                        held.extend(entry.valid_until_ms.unwrap_or(0));
                    }
                    None => {
                        hosts.insert(host.clone(), Self::row(entry));
                    }
                },
                HostAct::Extended(untils) => {
                    for (host, until) in untils {
                        if let Some(held) = hosts.get_mut(host) {
                            held.extend(*until);
                        }
                    }
                }
                HostAct::Gateway { host, gateway } => {
                    let held = hosts.entry(host.clone()).or_default();
                    held.gateway = *gateway;
                    if *gateway {
                        held.instance_uids.clear();
                    }
                }
                HostAct::Forgotten {
                    hosts: ended,
                    now_ms,
                } => hosts.retain(|name, held| {
                    !ended.contains(name)
                        || held.gateway
                        || held.valid_until_ms.is_none_or(|t| t > *now_ms)
                }),
            }
            Ok(true)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.0.save_hosts(hosts)
        }
    }

    /// A store whose next read, once armed, takes what it holds and then waits for a go-ahead
    /// before it answers it, as a read of a large ledger takes its time.
    #[derive(Clone)]
    struct ReadHeld {
        inner: Arc<dyn LedgerStore>,
        hold: Arc<Mutex<Option<Hold>>>,
        loads: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl Default for ReadHeld {
        fn default() -> Self {
            Self::over(Arc::new(Memory::default()))
        }
    }

    /// The read a test holds open: `reading` says it has begun, `go` lets it answer.
    struct Reading {
        reading: std::sync::mpsc::Receiver<()>,
        go: std::sync::mpsc::Sender<()>,
    }

    impl ReadHeld {
        fn over(inner: Arc<dyn LedgerStore>) -> Self {
            ReadHeld {
                inner,
                hold: Arc::default(),
                loads: Arc::default(),
            }
        }

        /// Over a store that writes the Hosts by act.
        fn by_act() -> Self {
            Self::over(Arc::new(ByAct::default()))
        }

        /// Holds the next read open; counts the reads from here on.
        fn arm(&self) -> Reading {
            let (began, reading) = std::sync::mpsc::sync_channel(1);
            let (go, wait) = std::sync::mpsc::channel();
            *self.hold.lock().expect("lock") = Some((began, wait));
            self.loads.store(0, Ordering::SeqCst);
            Reading { reading, go }
        }
    }

    impl LedgerStore for ReadHeld {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.inner.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.inner.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            self.loads.fetch_add(1, Ordering::SeqCst);
            let ledger = self.inner.load()?;
            let hold = self.hold.lock().expect("lock").take();
            if let Some((began, wait)) = hold {
                began.send(()).map_err(|e| e.to_string())?;
                wait.recv_timeout(PATIENCE)
                    .map_err(|_| "held past the test's patience".to_string())?;
            }
            Ok(ledger)
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.inner.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.inner.remove_issued(id, now_ms)
        }
        fn register_issued(
            &self,
            issued: &Issued,
            bounds: &RegisterBounds,
        ) -> Result<Registered, String> {
            self.inner.register_issued(issued, bounds)
        }
        fn register_minting(
            &self,
            issued: &Issued,
            bounds: &RegisterBounds,
            mint: Option<(&str, &Host)>,
            bootstrap: Option<&CertId>,
        ) -> Result<Registered, String> {
            self.inner.register_minting(issued, bounds, mint, bootstrap)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.inner.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.inner.remove_revocation(id)
        }
        fn bind(&self, instance_uid: &str, host: &str) -> Result<Bound, String> {
            self.inner.bind(instance_uid, host)
        }
        fn bind_seen(&self, instance_uid: &str, host: &str, row: &Host) -> Result<Bound, String> {
            self.inner.bind_seen(instance_uid, host, row)
        }
        fn unbind(&self, instance_uid: &str) -> Result<Option<String>, String> {
            self.inner.unbind(instance_uid)
        }
        fn rebind(&self, old: &str, new: &str) -> Result<Option<(String, Bound)>, String> {
            self.inner.rebind(old, new)
        }
        fn unbind_host(&self, host: &str) -> Result<(), String> {
            self.inner.unbind_host(host)
        }
        fn writes_hosts_by_act(&self) -> bool {
            self.inner.writes_hosts_by_act()
        }
        fn write_host_act(&self, act: &HostAct) -> Result<bool, String> {
            self.inner.write_host_act(act)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.inner.save_hosts(hosts)
        }
    }

    fn open_held(store: &ReadHeld) -> Arc<Revocations> {
        Arc::new(
            Revocations::open(
                Box::new(store.clone()),
                Arc::new(Manual(AtomicU64::new(NOW))),
                vec![Authority {
                    role: "client".into(),
                    subject: name_hash(CA),
                    name: "CN=fleet client CA".into(),
                }],
            )
            .expect("open"),
        )
    }

    /// Starts a reload whose read the store holds open, and answers once the read has begun.
    fn reload_held(
        store: &ReadHeld,
        revocations: &Arc<Revocations>,
    ) -> (
        std::sync::mpsc::Sender<()>,
        std::thread::JoinHandle<Result<(), String>>,
    ) {
        let Reading { reading, go } = store.arm();
        let reloader = {
            let revocations = revocations.clone();
            std::thread::spawn(move || revocations.reload_ledger())
        };
        reading.recv_timeout(PATIENCE).expect("the read has begun");
        (go, reloader)
    }

    /// A revocation check, `speaks_for` and a report's check wait for a reload's swap only, not
    /// for its read of the store, and a reload no act of this instance's own crossed is swapped in
    /// after one read.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_check_does_not_wait_for_a_reloads_read() {
        let store = ReadHeld::default();
        let revocations = open_held(&store);
        // Another instance revokes a1 and binds an Agent to h1.
        store
            .inner
            .add_revocation(
                &Revocation {
                    id: "other".into(),
                    revoked: Revoked::Certificate {
                        authority: "client".into(),
                        issuers: vec![name_hash(CA)],
                        serial: "a1".into(),
                    },
                    revoked_ms: NOW,
                },
                MAX_REVOCATIONS,
            )
            .expect("another instance revokes");
        store
            .inner
            .save_hosts(&BTreeMap::from([(
                "h1".to_string(),
                Host {
                    instance_uids: [hex::encode([1; 16])].into(),
                    ..Host::default()
                },
            )]))
            .expect("another instance binds");
        let (go, reloader) = reload_held(&store, &revocations);
        let (answered, answer) = std::sync::mpsc::channel();
        {
            let revocations = revocations.clone();
            std::thread::spawn(move || {
                let revoked = revocations.is_certificate_revoked(&id("a1"));
                let speaks = revocations.speaks_for("h1");
                let reports = revocations.may_report("h1", &[1; 16]);
                let _ = answered.send((revoked, speaks, reports));
            });
        }
        let checked = answer.recv_timeout(std::time::Duration::from_secs(10));
        go.send(()).expect("go");
        let (revoked, speaks, reports) = checked.expect("answered while the read is held open");
        assert!(!revoked, "answered from what was held before the read");
        assert_eq!(speaks, SpeaksFor::Agents(BTreeSet::new()));
        assert!(reports.is_ok());
        reloader.join().expect("reloader").expect("reloaded");
        assert_eq!(store.loads.load(Ordering::SeqCst), 1, "read once");
        assert!(revocations.is_certificate_revoked(&id("a1")));
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents([hex::encode([1; 16])].into())
        );
    }

    /// An act of this instance's own committed while a reload reads the store holds once the read
    /// ends: the read is not swapped in, and the store is read again.
    ///
    /// Crossed on both shapes of store: one that writes the Hosts whole once the lock is released,
    /// and one that writes each act under it, as the PostgreSQL store, the one reloaded, does.
    fn an_own_act_outlives_a_reload(
        setup: impl Fn(&Revocations),
        act: impl Fn(&Revocations),
        holds: impl Fn(&Revocations) -> bool,
    ) {
        for (shape, store) in [
            ("whole", ReadHeld::default()),
            ("by act", ReadHeld::by_act()),
        ] {
            let revocations = open_held(&store);
            setup(&revocations);
            let (go, reloader) = reload_held(&store, &revocations);
            act(&revocations);
            assert!(
                holds(&revocations),
                "{shape}: the act holds before the read ends"
            );
            go.send(()).expect("go");
            reloader.join().expect("reloader").expect("reloaded");
            assert!(
                holds(&revocations),
                "{shape}: the read taken before the act put it back"
            );
            assert_eq!(store.loads.load(Ordering::SeqCst), 2, "{shape}: read again");
        }
    }

    fn uid(n: u8) -> String {
        hex::encode([n; 16])
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_revocation_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |r| r.record(facts("a1", FAR), &[1; 16], None).expect("record"),
            |r| {
                r.revoke_certificate("client", "a1").expect("revoke");
            },
            |r| r.is_certificate_revoked(&id("a1")),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_lift_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |r| {
                r.record(facts("a1", FAR), &[1; 16], None).expect("record");
                r.revoke_certificate("client", "a1").expect("revoke");
            },
            |r| {
                let entry = r.list().pop().expect("an entry");
                assert!(r.lift(&entry.id).expect("lift"));
            },
            |r| !r.is_certificate_revoked(&id("a1")),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_binding_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |r| {
                r.record(on_host("a1", "h1"), &[1; 16], None)
                    .expect("record")
            },
            // The end of the certificate the Host already holds: the report binds, and moves its
            // valid until nowhere.
            |r| {
                r.check_report("h1", &SubjectValues::default(), NOW + 1_000_000, &[1; 16])
                    .expect("binds");
            },
            |r| r.speaks_for("h1") == SpeaksFor::Agents([uid(1)].into()),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_valid_until_moved_during_a_reload_holds() {
        let until = |r: &Revocations| {
            r.hosts()
                .into_iter()
                .find(|(n, ..)| n == "h1")
                .and_then(|(_, host, _)| host.valid_until_ms)
        };
        an_own_act_outlives_a_reload(
            |r| {
                r.check_report("h1", &SubjectValues::default(), NOW + 1_000, &[1; 16])
                    .expect("binds");
            },
            |r| {
                r.check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
                    .expect("extends");
            },
            move |r| until(r) == Some(FAR),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_register_write_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |_| {},
            |r| {
                r.record(on_host("a1", "h1"), &[1; 16], None)
                    .expect("record")
            },
            |r| r.issued_entry(&id("a1")).is_some() && r.hosts().iter().any(|(n, ..)| n == "h1"),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_release_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |r| {
                r.check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
                    .expect("binds");
            },
            |r| r.release(&[1; 16]).expect("release"),
            |r| r.speaks_for("h1") == SpeaksFor::Agents(BTreeSet::new()),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_rekey_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |r| {
                r.check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
                    .expect("binds");
            },
            |r| r.rebind(&[1; 16], &[2; 16]).expect("rebind"),
            |r| r.speaks_for("h1") == SpeaksFor::Agents([uid(2)].into()),
        );
    }

    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_gateway_mark_made_during_a_reload_holds() {
        an_own_act_outlives_a_reload(
            |r| {
                r.check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
                    .expect("binds");
            },
            |r| assert!(r.set_gateway("h1", true).expect("mark")),
            |r| r.is_gateway("h1"),
        );
    }

    /// What [`ActHooked`] runs once at a point of a write.
    type Hook = Arc<Mutex<Option<Box<dyn FnOnce() + Send>>>>;

    /// A store that writes by act, as [`ByAct`] does, and runs a hook once before a binding is
    /// written, before a Host is written, and after it is.
    #[derive(Clone, Default)]
    struct ActHooked {
        inner: ByAct,
        before_bind: Hook,
        before_host: Hook,
        after_host: Hook,
        /// Host writes refused, as a database that does not answer.
        failing_host: Arc<std::sync::atomic::AtomicBool>,
    }

    /// Waits for `reloader` within the test's patience, and answers what it answered.
    fn joined(reloader: std::thread::JoinHandle<Result<(), String>>) -> Result<(), String> {
        let deadline = std::time::Instant::now() + PATIENCE;
        while !reloader.is_finished() {
            assert!(
                std::time::Instant::now() < deadline,
                "the reload never ended"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        reloader.join().expect("reloader")
    }

    fn run(hook: &Hook) {
        let hook = hook.lock().expect("hook lock").take();
        if let Some(hook) = hook {
            hook();
        }
    }

    impl LedgerStore for ActHooked {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.inner.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.inner.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            self.inner.load()
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.inner.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.inner.remove_issued(id, now_ms)
        }
        fn register_minting(
            &self,
            issued: &Issued,
            bounds: &RegisterBounds,
            mint: Option<(&str, &Host)>,
            bootstrap: Option<&CertId>,
        ) -> Result<Registered, String> {
            self.inner.register_minting(issued, bounds, mint, bootstrap)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.inner.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.inner.remove_revocation(id)
        }
        fn bind(&self, instance_uid: &str, host: &str) -> Result<Bound, String> {
            self.inner.bind(instance_uid, host)
        }
        fn bind_seen(&self, instance_uid: &str, host: &str, row: &Host) -> Result<Bound, String> {
            run(&self.before_bind);
            self.inner.bind_seen(instance_uid, host, row)
        }
        fn unbind(&self, instance_uid: &str) -> Result<Option<String>, String> {
            self.inner.unbind(instance_uid)
        }
        fn writes_hosts_by_act(&self) -> bool {
            true
        }
        fn write_host_act(&self, act: &HostAct) -> Result<bool, String> {
            run(&self.before_host);
            if self.failing_host.load(Ordering::SeqCst) {
                return Err("the Host is not written".to_string());
            }
            let known = self.inner.write_host_act(act)?;
            run(&self.after_host);
            Ok(known)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.inner.save_hosts(hosts)
        }
    }

    /// The register on a store whose reads a test may hold open, over a store whose writes it may
    /// hook, and the two.
    fn hooked_register() -> (Arc<Revocations>, ReadHeld, ActHooked) {
        let hooked = ActHooked::default();
        let store = ReadHeld::over(Arc::new(hooked.clone()));
        (open_held(&store), store, hooked)
    }

    /// A reload whose read began after a report's binding was decided, and read the store before
    /// the binding was written, is not swapped in once the binding is taken up: taking it up is an
    /// act of this instance's own, and the store is read again.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_reload_that_read_before_a_binding_was_written_does_not_undo_it() {
        let (revocations, store, hooked) = hooked_register();
        // The Host is there with its valid until, so the report binds and moves nothing else.
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[2; 16])
            .expect("binds");
        let held = Arc::new(Mutex::new(None));
        {
            let (revocations, store, held) = (revocations.clone(), store.clone(), held.clone());
            *hooked.before_bind.lock().expect("hook lock") = Some(Box::new(move || {
                *held.lock().expect("held") = Some(reload_held(&store, &revocations));
            }));
        }
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("binds");
        let (go, reloader) = held.lock().expect("held").take().expect("a reload began");
        go.send(()).expect("go");
        joined(reloader).expect("reloaded");
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents([uid(1), uid(2)].into()),
            "the binding holds"
        );
        assert_eq!(store.loads.load(Ordering::SeqCst), 2, "read again");

        // So does one whose Host is not written after it.
        let (revocations, store, hooked) = hooked_register();
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[2; 16])
            .expect("binds");
        hooked.failing_host.store(true, Ordering::SeqCst);
        let held = Arc::new(Mutex::new(None));
        {
            let (revocations, store, held) = (revocations.clone(), store.clone(), held.clone());
            *hooked.before_bind.lock().expect("hook lock") = Some(Box::new(move || {
                *held.lock().expect("held") = Some(reload_held(&store, &revocations));
            }));
        }
        assert!(
            revocations
                .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
                .is_err(),
            "the Host write fails"
        );
        let (go, reloader) = held.lock().expect("held").take().expect("a reload began");
        go.send(()).expect("go");
        joined(reloader).expect("reloaded");
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents([uid(1), uid(2)].into()),
            "the binding written holds"
        );
    }

    /// A reload that read the store before a Host's valid until was written does not leave it
    /// moved back, whether it is swapped in before the write is taken up or would be after it.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_reload_that_read_before_a_valid_until_was_written_does_not_move_it_back() {
        let until = |r: &Revocations| {
            r.hosts()
                .into_iter()
                .find(|(n, ..)| n == "h1")
                .and_then(|(_, host, _)| host.valid_until_ms)
        };
        // Swapped in after the write is taken up: refused, and read again.
        let (revocations, store, hooked) = hooked_register();
        revocations
            .check_report("h1", &SubjectValues::default(), NOW + 1_000, &[1; 16])
            .expect("binds");
        let held = Arc::new(Mutex::new(None));
        {
            let (revocations, store, held) = (revocations.clone(), store.clone(), held.clone());
            *hooked.before_host.lock().expect("hook lock") = Some(Box::new(move || {
                *held.lock().expect("held") = Some(reload_held(&store, &revocations));
            }));
        }
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("extends");
        let (go, reloader) = held.lock().expect("held").take().expect("a reload began");
        go.send(()).expect("go");
        joined(reloader).expect("reloaded");
        assert_eq!(until(&revocations), Some(FAR), "after the take-up");
        assert_eq!(store.loads.load(Ordering::SeqCst), 2, "read again");

        // Swapped in between the write and its taking up: moved forward again.
        let (revocations, store, hooked) = hooked_register();
        revocations
            .check_report("h1", &SubjectValues::default(), NOW + 1_000, &[1; 16])
            .expect("binds");
        let held = Arc::new(Mutex::new(None));
        {
            let (revocations, store, held) = (revocations.clone(), store.clone(), held.clone());
            *hooked.before_host.lock().expect("hook lock") = Some(Box::new(move || {
                *held.lock().expect("held") = Some(reload_held(&store, &revocations));
            }));
        }
        {
            let held = held.clone();
            *hooked.after_host.lock().expect("hook lock") = Some(Box::new(move || {
                let (go, reloader) = held.lock().expect("held").take().expect("a reload began");
                go.send(()).expect("go");
                joined(reloader).expect("reloaded");
            }));
        }
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("extends");
        assert_eq!(until(&revocations), Some(FAR), "before the take-up");
    }

    /// A revocation check, a handshake's Gateway test and another report's check do not wait for a
    /// report's binding or its Host to be written.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_check_does_not_wait_for_a_binding_or_a_host_to_be_written() {
        let (revocations, _store, hooked) = hooked_register();
        let checks = |revocations: &Arc<Revocations>| {
            let (answered, answer) = std::sync::mpsc::channel();
            let revocations = revocations.clone();
            std::thread::spawn(move || {
                let revoked = revocations.is_certificate_revoked(&id("a1"));
                let gateway = revocations.is_gateway("h2");
                let reports =
                    revocations.check_report("h2", &SubjectValues::default(), FAR, &[2; 16]);
                let _ = answered.send((revoked, gateway, reports));
            });
            answer
        };
        let (during_bind, during_host) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(None)));
        {
            let (revocations, during) = (revocations.clone(), during_bind.clone());
            *hooked.before_bind.lock().expect("hook lock") = Some(Box::new(move || {
                *during.lock().expect("during") = Some(checks(&revocations).recv_timeout(PATIENCE));
            }));
        }
        {
            let (revocations, during) = (revocations.clone(), during_host.clone());
            *hooked.before_host.lock().expect("hook lock") = Some(Box::new(move || {
                *during.lock().expect("during") = Some(checks(&revocations).recv_timeout(PATIENCE));
            }));
        }
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[1; 16])
            .expect("binds");
        for (what, during) in [("binding", during_bind), ("host", during_host)] {
            let (revoked, gateway, reports) = during
                .lock()
                .expect("during")
                .take()
                .expect("checked")
                .unwrap_or_else(|_| panic!("answered while the {what} is written"));
            assert!(!revoked && !gateway);
            reports.expect("the other report is admitted");
        }
    }

    /// A Host's bound counts the bindings this instance is writing: a report of another Agent
    /// of a Host one short of its bound, made while the last binding is written, is refused, and
    /// so it is after a reload swapped in meanwhile, which carries the count over.
    /// Verifies: SEC-admission-bootstrap-ca-optional, Q-2
    #[test]
    fn a_binding_being_written_counts_against_the_hosts_bound() {
        let (revocations, store, hooked) = hooked_register();
        for n in 0..MAX_UIDS_PER_HOST - 1 {
            let uid = (n as u32).to_be_bytes();
            let mut instance_uid = [0u8; 16];
            instance_uid[..4].copy_from_slice(&uid);
            revocations
                .check_report("h1", &SubjectValues::default(), FAR, &instance_uid)
                .expect("binds");
        }
        let (answered, answer) = std::sync::mpsc::channel();
        {
            let revocations = revocations.clone();
            *hooked.before_bind.lock().expect("hook lock") = Some(Box::new(move || {
                // A reload is read and swapped in while the binding is written.
                let (go, reloader) = reload_held(&store, &revocations);
                go.send(()).expect("go");
                joined(reloader).expect("reloaded");
                let (reported, report) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = reported.send(revocations.check_report(
                        "h1",
                        &SubjectValues::default(),
                        FAR,
                        &[0xee; 16],
                    ));
                });
                let _ = answered.send(report.recv_timeout(PATIENCE));
            }));
        }
        revocations
            .check_report("h1", &SubjectValues::default(), FAR, &[0xff; 16])
            .expect("the last one binds");
        let other = answer
            .recv_timeout(PATIENCE)
            .expect("checked")
            .expect("answered while the last binding is written");
        assert!(
            other.is_err_and(|e| e.contains("already speaks for")),
            "refused at the bound"
        );
        match revocations.speaks_for("h1") {
            SpeaksFor::Agents(bound) => assert_eq!(bound.len(), MAX_UIDS_PER_HOST),
            SpeaksFor::Any => panic!("not a Gateway"),
        }
    }

    /// A store each of whose reads, made while the state lock is free, sees an act of the
    /// instance's own commit, as in a wave of enrolments on this instance.
    #[derive(Clone, Default)]
    struct Acting {
        inner: Memory,
        revocations: Arc<std::sync::OnceLock<std::sync::Weak<Revocations>>>,
        loads: Arc<std::sync::atomic::AtomicUsize>,
    }

    impl LedgerStore for Acting {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.inner.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.inner.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            let n = self.loads.fetch_add(1, Ordering::SeqCst);
            // Past this the reload would read for ever: answered as a failed read instead.
            if n > 10 * RELOAD_SWAPS_REFUSED {
                return Err("the reload never swapped its read in".into());
            }
            let ledger = self.inner.load()?;
            let revocations = self.revocations.get().and_then(std::sync::Weak::upgrade);
            if let Some(revocations) = revocations {
                // Free only while the read runs outside the lock; the read under it acts not.
                let free = revocations.state.try_lock().is_ok();
                if free {
                    revocations
                        .revoke_certificate("client", &format!("{:x}", 0xa0 + n))
                        .expect("an own revocation");
                }
            }
            Ok(ledger)
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.inner.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.inner.remove_issued(id, now_ms)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.inner.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.inner.remove_revocation(id)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.inner.save_hosts(hosts)
        }
    }

    /// Own acts that keep crossing a reload's reads do not keep it from ending: after
    /// `RELOAD_SWAPS_REFUSED` refused swaps it reads once under the lock and swaps that in, with
    /// another instance's act and every own act held.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_reload_crossed_by_own_acts_ends_after_its_bounded_reads() {
        let store = Acting::default();
        let revocations = Arc::new(
            Revocations::open(
                Box::new(store.clone()),
                Arc::new(Manual(AtomicU64::new(NOW))),
                vec![Authority {
                    role: "client".into(),
                    subject: name_hash(CA),
                    name: "CN=fleet client CA".into(),
                }],
            )
            .expect("open"),
        );
        store
            .revocations
            .set(Arc::downgrade(&revocations))
            .expect("set once");
        // Another instance binds an Agent to h1.
        store
            .inner
            .save_hosts(&BTreeMap::from([(
                "h1".to_string(),
                Host {
                    instance_uids: [uid(1)].into(),
                    ..Host::default()
                },
            )]))
            .expect("another instance binds");
        store.loads.store(0, Ordering::SeqCst);
        revocations.reload_ledger().expect("the reload ends");
        assert_eq!(
            store.loads.load(Ordering::SeqCst),
            RELOAD_SWAPS_REFUSED + 1,
            "the bounded reads, then one under the lock"
        );
        assert_eq!(
            revocations.speaks_for("h1"),
            SpeaksFor::Agents([uid(1)].into())
        );
        for n in 0..RELOAD_SWAPS_REFUSED {
            assert!(
                revocations.is_certificate_revoked(&id(&format!("{:x}", 0xa0 + n))),
                "own revocation {n} held"
            );
        }
        assert_eq!(
            revocations.list(),
            store.inner.load().expect("load").revocations,
            "the read under the lock holds what the store holds"
        );
    }

    /// Two reloads at once never swap an older read over a newer one: the second reads once the
    /// first has swapped.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_reload_never_swaps_an_older_read_over_a_newer_one() {
        let store = ReadHeld::default();
        let revocations = open_held(&store);
        let (go, first) = reload_held(&store, &revocations);
        // Another instance revokes a1 after the first read began.
        store
            .inner
            .add_revocation(
                &Revocation {
                    id: "other".into(),
                    revoked: Revoked::Certificate {
                        authority: "client".into(),
                        issuers: vec![name_hash(CA)],
                        serial: "a1".into(),
                    },
                    revoked_ms: NOW,
                },
                MAX_REVOCATIONS,
            )
            .expect("another instance revokes");
        // The first reload holds the reloads' lock while its read is open, so a second waits.
        assert!(
            revocations.reloading.try_lock().is_err(),
            "a reload's read runs without the reloads' lock"
        );
        let (done, second) = std::sync::mpsc::channel();
        {
            let revocations = revocations.clone();
            std::thread::spawn(move || {
                let _ = done.send(revocations.reload_ledger());
            });
        }
        go.send(()).expect("go");
        first.join().expect("first").expect("first reloaded");
        second
            .recv_timeout(PATIENCE)
            .expect("the second reload ends")
            .expect("second reloaded");
        assert!(
            revocations.is_certificate_revoked(&id("a1")),
            "the older read was swapped in last"
        );
    }

    /// A store whose next read, once armed, panics.
    #[derive(Clone, Default)]
    struct PanicsOnce {
        inner: Memory,
        armed: Arc<std::sync::atomic::AtomicBool>,
    }

    impl LedgerStore for PanicsOnce {
        fn read_issued(&self, id: &CertId) -> Result<Option<Issued>, String> {
            self.inner.read_issued(id)
        }
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.inner.host_holds(host, issuers)
        }

        fn load(&self) -> Result<Ledger, String> {
            assert!(
                !self.armed.swap(false, Ordering::SeqCst),
                "a read that panics"
            );
            self.inner.load()
        }
        fn put_issued(&self, issued: &Issued) -> Result<(), String> {
            self.inner.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.inner.remove_issued(id, now_ms)
        }
        fn add_revocation(&self, entry: &Revocation, bound: usize) -> Result<Added, String> {
            self.inner.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.inner.remove_revocation(id)
        }
        fn save_hosts(&self, hosts: &BTreeMap<String, Host>) -> Result<(), String> {
            self.inner.save_hosts(hosts)
        }
    }

    /// A reload whose read panicked does not end the reloads after it: the next one reads and
    /// swaps, and takes up what another instance committed.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_reload_after_one_that_panicked_still_swaps() {
        let store = PanicsOnce::default();
        let revocations = Arc::new(
            Revocations::open(
                Box::new(store.clone()),
                Arc::new(Manual(AtomicU64::new(NOW))),
                vec![Authority {
                    role: "client".into(),
                    subject: name_hash(CA),
                    name: "CN=fleet client CA".into(),
                }],
            )
            .expect("open"),
        );
        store
            .inner
            .add_revocation(
                &Revocation {
                    id: "other".into(),
                    revoked: Revoked::Certificate {
                        authority: "client".into(),
                        issuers: vec![name_hash(CA)],
                        serial: "a1".into(),
                    },
                    revoked_ms: NOW,
                },
                MAX_REVOCATIONS,
            )
            .expect("another instance revokes");
        store.armed.store(true, Ordering::SeqCst);
        let panicked = {
            let revocations = revocations.clone();
            std::thread::spawn(move || revocations.reload_ledger()).join()
        };
        assert!(panicked.is_err(), "the armed read panics");
        assert!(!revocations.is_certificate_revoked(&id("a1")));
        revocations.reload_ledger().expect("the next reload reads");
        assert!(revocations.is_certificate_revoked(&id("a1")));
    }
}
