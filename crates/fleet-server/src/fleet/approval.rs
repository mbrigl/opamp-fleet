//! Enrolment and certificates (SRV-state-stores-contract-pair §9,
//! SEC-admission-bootstrap-ca-optional, SEC-enrolment-bootstrap-or-token): the approval of an
//! enrolment and its take-back, the answer an enrolling Agent is given, the issuing and renewal of
//! a host certificate on the connection the request arrived over, the records of what was issued
//! and signed, each written with its decision, and the mark of a host as a Gateway
//! (SEC-enrolment-bootstrap-or-token §17). Its entry points are methods of `AppState`.
//!
//! It also holds the answers every refused report gets (`bad_request`, `unavailable` and what a
//! refused certificate request is told), which it answers with itself and which `session` uses:
//! `approval` ranks below `session` (SRV-groups-ranked-stores-behind-ports).

use hivevm_opamp::proto::{
    OpAmpConnectionSettings, ServerCapabilities, ServerToAgent, TlsCertificate,
};
use hivevm_opamp::uid::InstanceUid;
use tracing::{info, warn};

use crate::domain::agent_store::PersistedAgent;
use crate::domain::audit::Entry;
use crate::trust::enrolment::{DecisionError, Recorder, Registrar};
use crate::trust::revocation::{CertId, Facts, Presented, Signed, SubjectValues};

use super::{
    compose_settings_offer, AppState, Ending, Processed, TelemetryOffer, SERVER_CAPABILITIES,
};
use crate::trust::signing::{CertificateSigner, KeyKind, UseCase};

impl AppState {
    /// Records a certificate the client CA signed on a renewal, before it is offered
    /// (SRV-state-stores-contract-pair §9, SEC-audit-records-chained §1). An approval records
    /// through [`Approving`].
    ///
    /// For a move, `moves_to` picks the issuers of the kind it moves to, and the register checks
    /// again in its write that the Host has not moved meanwhile (SEC-post-quantum-hybrid
    /// §43). That refusal is answered [`HOST_MOVED`](crate::trust::revocation::HOST_MOVED),
    /// unprefixed, so the caller can tell it from a write that failed.
    fn record_issued(
        &self,
        signed: &Signed,
        instance_uid: &[u8],
        predecessor: Option<CertId>,
        moves_to: Option<&dyn Fn(&str) -> bool>,
    ) -> Result<(), String> {
        self.audited(self.signature_entry(signed, instance_uid, predecessor.as_ref(), None))?;
        let Some(revocations) = &self.revocations else {
            return Ok(());
        };
        let recorded = match moves_to {
            Some(issued_by) => {
                revocations.record_move(signed.facts.clone(), instance_uid, predecessor, issued_by)
            }
            None => revocations.record(signed.facts.clone(), instance_uid, predecessor),
        };
        recorded.map_err(|e| {
            if e == crate::trust::revocation::HOST_MOVED {
                e
            } else {
                format!("cannot record the issued certificate: {e}")
            }
        })
    }

    /// The audit entry of a signature, `issuance.signed` (SEC-audit-records-chained §1):
    /// `predecessor` for a renewal, and for an enrolment the request it approves.
    fn signature_entry(
        &self,
        signed: &Signed,
        instance_uid: &[u8],
        predecessor: Option<&CertId>,
        request: Option<&str>,
    ) -> Entry {
        Entry::new("issuance.signed", "issued")
            .with(
                "kind",
                if predecessor.is_some() {
                    "renewal"
                } else {
                    "enrolment"
                },
            )
            .with("issuer", signed.facts.issuer_name.clone())
            .with(
                "authority",
                self.revocations.as_ref().and_then(|revocations| {
                    revocations
                        .authority_of(&signed.facts.id.issuer)
                        .map(|authority| authority.role.clone())
                }),
            )
            .with("serial", signed.facts.id.serial.clone())
            .with("subject", signed.facts.subject.clone())
            .with("key_fingerprint", signed.facts.key_fingerprint.clone())
            .with("instance_uid", hex::encode(instance_uid))
            .with(
                "predecessor_serial",
                predecessor.map(|id| id.serial.clone()),
            )
            .with("request", request.map(str::to_string))
    }

    /// What a CSR renews, the host the new certificate is for (CLT-modes-and-gateway-bounds §18),
    /// and the subject values it carries on (SEC-enrolment-bootstrap-or-token §18). A renewal proof
    /// names the certificate whose key signed the new one — through a Gateway too — and the host
    /// and the values carry on from it; without one, the certificate the connection presented is
    /// renewed, unless its host is marked as a Gateway (CLT-modes-and-gateway-bounds §18). A
    /// bootstrap proof makes the request an enrolment, which a member does not make
    /// (CLT-modes-and-gateway-bounds §25) — unless it proves the very certificate the connection
    /// presented: a Client cannot tell a certificate an operator provisioned from a bootstrap
    /// certificate, and proves whichever it holds. The host and the values come from the register,
    /// as [`carried_on`](Self::carried_on) says.
    fn renews(
        &self,
        ca: &dyn CertificateSigner,
        csr: &str,
        presented: Option<&Presented>,
    ) -> Result<(Option<CertId>, String, SubjectValues, UseCase), Refusal> {
        if let Some(old) = ca.renewal_proof(csr)? {
            if self
                .revocations
                .as_ref()
                .is_some_and(|revocations| revocations.is_certificate_revoked(&old.id))
            {
                return Err("the certificate this request renews is revoked"
                    .to_string()
                    .into());
            }
            let (host, subject) = self.carried_on(
                &old.id,
                &old.key_fingerprint,
                old.host.as_deref(),
                &old.subject_values,
            )?;
            return Ok((Some(old.id), host, subject, UseCase::Renewal));
        }
        // A proof of the certificate presented is that certificate's renewal, and without a
        // certificate presented — `Admission::open`, which no Server serves — nothing is enrolled.
        let enrols = match (ca.bootstrap_proof_id(csr)?, presented) {
            (Some(named), Some(presented)) => named != presented.id,
            _ => false,
        };
        Ok(match presented {
            Some(presented) => {
                let (host, subject) = self.carried_on(
                    &presented.id,
                    &presented.key_fingerprint,
                    presented.host.as_deref(),
                    &presented.subject_values,
                )?;
                // Behind a Gateway the presented certificate is the Gateway's, and its host carries
                // the mark: a CSR without a proof would hand the Gateway's powers to whoever sent
                // it (CLT-modes-and-gateway-bounds §18). The host the certificate names is asked
                // too, as the connection speaks for it: a Gateway on a certificate an operator
                // provisioned is marked under that host, while its renewal lands under the derived
                // one.
                let named = presented.host.clone().unwrap_or_else(|| {
                    fleet_protocol::host::derived(&presented.id.issuer, &presented.id.serial)
                });
                let gateway = self.revocations.as_ref().is_some_and(|revocations| {
                    revocations.is_gateway(&host) || revocations.is_gateway(&named)
                });
                if enrols {
                    return Err(if gateway {
                        "a bootstrap proof through a Gateway is an enrolment request, not a renewal"
                            .to_string()
                    } else {
                        MEMBER_DOES_NOT_ENROL.to_string()
                    }
                    .into());
                }
                if gateway {
                    return Err(NEEDS_A_PROOF.to_string().into());
                }
                (
                    Some(presented.id.clone()),
                    host,
                    subject,
                    UseCase::MemberCsr,
                )
            }
            None => (
                None,
                InstanceUid::default().to_string(),
                SubjectValues::default(),
                UseCase::MemberCsr,
            ),
        })
    }

    /// The host and the subject values a renewal of the certificate `id` carries on, in every
    /// build (SEC-post-quantum-hybrid §43). A certificate the register holds carries on the
    /// register entry's, whatever it names itself, and one the register holds under another key
    /// is a twin, minted with the client CA's key, and refused. A certificate the register does
    /// not hold, one an operator provisioned or one minted, gets the host derived from its issuer
    /// and serial, the same on every retry, whatever its SAN names, so it neither lands under a
    /// real host nor counts toward that host's bound (SEC-enrolment-bootstrap-or-token §17),
    /// and carries on the values it names. The register is asked as the store holds it now, as
    /// another instance may have registered it a moment ago; a store that cannot be read is
    /// answered `Unavailable`, never taken for a register without it. A state without a
    /// register, which no Server runs but `Admission::open` serves, carries on the host the
    /// certificate names, `named`, as it holds nothing to check it against.
    fn carried_on(
        &self,
        id: &CertId,
        key_fingerprint: &str,
        named: Option<&str>,
        values: &SubjectValues,
    ) -> Result<(String, SubjectValues), Refusal> {
        let derived = || fleet_protocol::host::derived(&id.issuer, &id.serial);
        let Some(revocations) = &self.revocations else {
            return Ok((named.map_or_else(derived, str::to_string), values.clone()));
        };
        let entry = revocations.registered(id).map_err(|e| {
            Refusal::Unavailable(format!("cannot read the register for a renewal: {e}"))
        })?;
        match entry {
            Some(entry) if entry.facts.key_fingerprint != key_fingerprint => {
                Err(RENEWS_A_TWIN.to_string().into())
            }
            Some(entry) => Ok((
                entry.facts.host.unwrap_or_else(derived),
                entry.facts.subject_values,
            )),
            None => Ok((derived(), values.clone())),
        }
    }

    /// Whether a request for an ML-DSA-65 key that renews `renewed`, for `host`, is signed at once
    /// (SEC-post-quantum-hybrid §43), once [`renews`](Self::renews) has applied the rules
    /// every renewal follows. An ML-DSA renewal of an ML-DSA certificate is signed when the
    /// register holds that certificate. A **move**, an ML-DSA request that renews a classical
    /// certificate, is signed when the register holds the renewed certificate, its chain goes
    /// back to an enrolment an operator approved, and the register holds no ML-DSA certificate
    /// of the Host. Every other move is answered `BadRequest`, and nothing is signed: the pending
    /// queue of moves is deferred to the backlog, and this refusal is the behaviour until then.
    /// Answers whether the request is a move, whose write asks the register again whether its Host
    /// has moved meanwhile ([`record_issued`](Self::record_issued)).
    fn signs_ml_dsa_at_once(
        &self,
        ca: &dyn CertificateSigner,
        renewed: Option<&CertId>,
        host: &str,
    ) -> Result<bool, Refusal> {
        let unreadable = |e: String| {
            Refusal::Unavailable(format!("cannot read the register for a renewal: {e}"))
        };
        let Some(renewed) = renewed else {
            return Err(MOVE_NOT_AT_ONCE.to_string().into());
        };
        let renews_ml_dsa = ca.issuer_kind(&renewed.issuer) == Some(KeyKind::MlDsa65);
        let registered = match &self.revocations {
            Some(revocations) => revocations.registered(renewed).map_err(unreadable)?,
            None => None,
        };
        let (Some(revocations), Some(_)) = (&self.revocations, registered) else {
            return Err(if renews_ml_dsa {
                RENEWS_AN_UNREGISTERED_ML_DSA.to_string()
            } else {
                format!("{MOVE_NOT_AT_ONCE}: the register does not hold the certificate it renews")
            }
            .into());
        };
        if renews_ml_dsa {
            return Ok(false);
        }
        if !revocations
            .rooted_in_enrolment(renewed)
            .map_err(unreadable)?
        {
            return Err(format!(
                "{MOVE_NOT_AT_ONCE}: the certificate it renews does not go back to an approved \
                 enrolment"
            )
            .into());
        }
        if revocations
            .host_holds(host, |issuer| {
                ca.issuer_kind(issuer) == Some(KeyKind::MlDsa65)
            })
            .map_err(unreadable)?
        {
            return Err(moved_already());
        }
        Ok(true)
    }

    /// Whether this Server signs the kind of key `csr_pem` asks to be certified
    /// (SEC-post-quantum-hybrid §43): what an enrolment request is checked for before it
    /// waits, so one an approval could not sign never reaches the queue. A Server without a
    /// client CA leaves it to the queue's own refusal.
    ///
    /// # Errors
    /// Returns the `BadRequest` text naming why.
    pub fn signs_requested_kind(&self, csr_pem: &str) -> Result<(), String> {
        match &self.client_ca {
            Some(ca) => ca.requested_kind(csr_pem).map(|_| ()),
            None => Ok(()),
        }
    }

    /// Approves one pending enrolment request: the client CA signs it
    /// (SEC-enrolment-bootstrap-or-token §16), with the subject values of the bootstrap certificate
    /// the request came with (CLT-modes-and-gateway-bounds §23).
    ///
    /// # Errors
    /// Returns [`DecisionError::NotFound`] when enrolment is off or the id is unknown,
    /// [`DecisionError::Subject`] when the bootstrap certificate's subject cannot be carried, and
    /// [`DecisionError::Sign`] when no CA is configured or it refuses the request.
    pub fn approve_enrolment(&self, id: &str) -> Result<String, DecisionError> {
        let enrolment = self.enrolment.as_ref().ok_or(DecisionError::NotFound)?;
        let signer = self.client_ca.as_deref().ok_or_else(|| {
            DecisionError::Sign("this Server issues no client certificates".into())
        })?;
        // A new host: its identity is minted here and carried by every renewal
        // (SEC-enrolment-bootstrap-or-token §17).
        let host = InstanceUid::default().to_string();
        let revoked = |bootstrap: &CertId| {
            self.revocations
                .as_ref()
                .is_some_and(|revocations| revocations.is_certificate_revoked(bootstrap))
        };
        // The Gateway the request came through, named in the approval's audit entry.
        let gateway = enrolment
            .pending()
            .into_iter()
            .find(|pending| pending.id == id)
            .and_then(|pending| pending.requester.gateway().map(str::to_string));
        let serial = enrolment.approve(id, signer, &host, &Approving(self), &revoked)?;
        // Recorded before the approval is answered (SRV-state-stores-contract-pair §9). The
        // decision is written already, so a record that cannot take it refuses nothing: the
        // register answers for it.
        if let Err(e) = self.audited(
            Entry::new("enrolment.approved", "approved")
                .with("id", id.to_string())
                .with("serial", serial.clone())
                .with("gateway", gateway),
        ) {
            tracing::warn!(error = %e, request = %id, serial = %serial, "cannot record an approval");
        }
        Ok(serial)
    }

    /// Takes back every approved request whose certificate the register does not hold, so it
    /// waits again, and records each signature as undecided: what a start does with a store that
    /// writes the decision before the register entry, after a write between the two failed
    /// (SRV-state-stores-contract-pair §9). `read` reads what a certificate, PEM, says about
    /// itself. Answers how many it took back.
    ///
    /// # Errors
    /// Returns an error when a decision cannot be taken back.
    pub fn take_back_unregistered_approvals(
        &self,
        read: &dyn Fn(&str) -> Result<Facts, String>,
    ) -> Result<usize, String> {
        let (Some(enrolment), Some(revocations)) = (&self.enrolment, &self.revocations) else {
            return Ok(0);
        };
        if enrolment.registers_with_its_decision() {
            return Ok(0);
        }
        let mut taken = 0;
        for (id, pem) in enrolment.approved() {
            let facts = match read(&pem) {
                Ok(facts) => facts,
                Err(e) => {
                    tracing::warn!(error = %e, request = %id, "an approved request's certificate does not read");
                    continue;
                }
            };
            if revocations.issued_entry(&facts.id).is_some() {
                continue;
            }
            enrolment.take_back(&id)?;
            Approving(self).undecided(
                &Signed { pem, facts },
                &id,
                crate::trust::enrolment::Undecided::RolledBack,
            );
            taken += 1;
        }
        Ok(taken)
    }

    /// What an enrolment connection is told (SEC-enrolment-bootstrap-or-token §14): the
    /// capabilities that say it may send a CSR, and — once its request is approved — the issued
    /// certificate, as an ordinary connection-settings offer with no private key in it.
    pub fn enrolment_answer(
        &self,
        instance_uid: &[u8],
        certificate: Option<String>,
    ) -> ServerToAgent {
        let mut capabilities = ServerCapabilities::AcceptsStatus as u64;
        if self.client_ca.is_some() {
            capabilities |= ServerCapabilities::AcceptsConnectionSettingsRequest as u64
                | ServerCapabilities::OffersConnectionSettings as u64;
        }
        ServerToAgent {
            instance_uid: instance_uid.to_vec(),
            capabilities,
            connection_settings: certificate.map(|cert| {
                compose_settings_offer(
                    Some(OpAmpConnectionSettings {
                        certificate: Some(TlsCertificate {
                            cert: cert.into_bytes(),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    TelemetryOffer::default(),
                )
            }),
            ..Default::default()
        }
    }

    /// Signs and records the certificate a report asked for (SEC-admission-bootstrap-ca-optional):
    /// signing it here, on the connection it arrived over, is the whole of the approval, since
    /// admission already required every proof this endpoint asks of any message, which is what the
    /// Baseline's flow means by awaiting one. A request the Server refuses, or one whose record
    /// cannot be written, which the Agent retries (SEC-audit-records-chained §5), is answered here,
    /// the report's record persisted.
    pub(super) fn issue(
        &self,
        csr: Vec<u8>,
        sender: &[u8],
        presented: Option<&Presented>,
        ending: &Ending,
        persisted: &PersistedAgent,
    ) -> Result<TlsCertificate, Box<Processed>> {
        let uid = ending.uid;
        // `Ok(Err(..))` is a request the Server refuses; `Err(..)` a record it cannot write,
        // which the Agent retries (SEC-audit-records-chained §5).
        let outcome: Result<Result<Signed, String>, String> = match &self.client_ca {
            // The Baseline's MUST when the Server cannot act on the request. An Agent reaching
            // here ignored the undeclared capability, so it is a client error.
            None => Ok(Err("this Server issues no client certificates".to_string())),
            Some(ca) => match String::from_utf8(csr)
                .map_err(|_| {
                    Refusal::from("the certificate signing request is not PEM".to_string())
                })
                .and_then(|csr| self.sign_and_record(ca.as_ref(), &csr, sender, presented))
            {
                Err(Refusal::BadRequest(e)) => Ok(Err(e)),
                Err(Refusal::Unavailable(e)) => Err(e),
                Ok(signed) => Ok(Ok(signed)),
            },
        };
        let refused = match outcome {
            Ok(Ok(signed)) => {
                info!(
                    agent = %uid,
                    serial = %signed.facts.id.serial,
                    "issued a client certificate"
                );
                return Ok(TlsCertificate {
                    cert: signed.pem.into_bytes(),
                    // The Agent generated its own key and keeps it — the point of the CSR flow —
                    // so the Server has nothing to put here and must not invent it.
                    private_key: Vec::new(),
                    ..Default::default()
                });
            }
            Err(e) => {
                warn!(agent = %uid, error = %e, "held back a certificate: a record it needs is unavailable");
                unavailable(ending.reported.as_bytes(), &e)
            }
            Ok(Err(e)) => {
                warn!(agent = %uid, error = %e, "refused a certificate signing request");
                self.audit_refusal(
                    Entry::new("issuance.refused", "refused")
                        .with("instance_uid", uid.to_string())
                        .with("reason", e.clone()),
                );
                bad_request(&e)
            }
        };
        // The report's updates are already in the record, so they are persisted even though no
        // certificate is issued (SRV-fleet-record-agents-hosts).
        if !self.persist_if_dirty(&uid, persisted) {
            return Err(Box::new(self.forgotten_elsewhere(&uid, &ending.reported)));
        }
        Err(Box::new(Processed {
            reply: refused,
            uid: Some(uid),
            disconnected: false,
        }))
    }

    /// Signs the request `csr` that `sender` sent over a connection that presented `presented`,
    /// and records it: the claims, what it renews, the rules of its key's kind, the signature and
    /// the register entry, in that order (SEC-admission-bootstrap-ca-optional,
    /// SEC-post-quantum-hybrid §43).
    fn sign_and_record(
        &self,
        ca: &dyn CertificateSigner,
        csr: &str,
        sender: &[u8],
        presented: Option<&Presented>,
    ) -> Result<Signed, Refusal> {
        // The message's own instance_uid, before any re-key (SEC-admission-bootstrap-ca-optional).
        ca.check_claims(csr, sender)?;
        // The Gateway exception comes first (SEC-post-quantum-hybrid §43).
        let (predecessor, host, subject, use_case) = self.renews(ca, csr, presented)?;
        let moves = ca.requested_kind(csr)? == KeyKind::MlDsa65
            && self.signs_ml_dsa_at_once(ca, predecessor.as_ref(), &host)?;
        let signed = ca.sign(csr, &host, &subject, use_case)?;
        let ml_dsa = |issuer: &str| ca.issuer_kind(issuer) == Some(KeyKind::MlDsa65);
        self.record_issued(
            &signed,
            sender,
            predecessor,
            moves.then_some(&ml_dsa as &dyn Fn(&str) -> bool),
        )
        .map_err(|e| {
            if e == crate::trust::revocation::HOST_MOVED {
                moved_already()
            } else {
                Refusal::Unavailable(e)
            }
        })?;
        Ok(signed)
    }

    /// Marks `host` as a Gateway, or not (SEC-enrolment-bootstrap-or-token §17); answers whether
    /// this Server knows the host. The mark decides whether the Agents arriving over it carry its
    /// values and how they group (SRV-fleet-record-agents-hosts §18 and §19), so every Agent is
    /// placed again.
    ///
    /// # Errors
    /// Returns an error when there is no host register or the change cannot be written.
    pub fn set_gateway(&self, host: &str, gateway: bool) -> Result<bool, String> {
        let revocations = self
            .revocations
            .as_ref()
            .ok_or_else(|| "revocation is not configured".to_string())?;
        let known = revocations.set_gateway(host, gateway)?;
        if known {
            self.place_all();
        }
        Ok(known)
    }
}

/// What an approval keeps of what it signed (SRV-state-stores-contract-pair §9): the signature in
/// the audit record before its decision is written, and its register entry and Host, prepared here,
/// written with the decision and taken up once it is.
struct Approving<'a>(&'a AppState);

/// An approval's refusal by the register.
fn register_refusal(e: String) -> DecisionError {
    if e == crate::trust::revocation::BOOTSTRAP_REVOKED {
        DecisionError::Revoked
    } else {
        DecisionError::Sign(format!("cannot record the issued certificate: {e}"))
    }
}

impl Registrar for Approving<'_> {
    fn register(&self, approved: &crate::trust::revocation::Approved) -> Result<(), DecisionError> {
        match &self.0.revocations {
            Some(revocations) => revocations
                .register_approved(approved)
                .map_err(register_refusal),
            None => Ok(()),
        }
    }

    fn committed(&self, approved: &crate::trust::revocation::Approved, written: Option<u64>) {
        if let Some(revocations) = &self.0.revocations {
            revocations.took_up_approved(approved, written);
        }
    }
}

impl Recorder for Approving<'_> {
    fn signed(
        &self,
        signed: &Signed,
        request: &str,
        instance_uid: &[u8],
        bootstrap: Option<&CertId>,
    ) -> Result<Option<crate::trust::revocation::Approved>, DecisionError> {
        let approved = match &self.0.revocations {
            Some(revocations) => Some(
                revocations
                    .prepare_approved(signed.facts.clone(), instance_uid, bootstrap)
                    .map_err(register_refusal)?,
            ),
            None => None,
        };
        self.0
            .audited(
                self.0
                    .signature_entry(signed, instance_uid, None, Some(request)),
            )
            .map_err(DecisionError::Sign)?;
        Ok(approved)
    }

    fn undecided(
        &self,
        signed: &Signed,
        request: &str,
        outcome: crate::trust::enrolment::Undecided,
    ) {
        let entry = Entry::new("issuance.undecided", outcome.outcome())
            .with("issuer", signed.facts.issuer_name.clone())
            .with("serial", signed.facts.id.serial.clone())
            .with("key_fingerprint", signed.facts.key_fingerprint.clone())
            .with("request", request.to_string());
        if let Err(e) = self.0.audited(entry) {
            tracing::warn!(error = %e, request = %request, serial = %signed.facts.id.serial, "cannot record a signature whose decision was not written");
        }
    }
}

/// The `ServerToAgent` for a report the Server cannot make sense of.
pub fn bad_request(message: &str) -> ServerToAgent {
    hivevm_opamp::server::protocol::bad_request(&[], SERVER_CAPABILITIES, message)
}

/// What a CSR with a bootstrap proof over a member's certificate is answered
/// (CLT-modes-and-gateway-bounds §25).
pub const MEMBER_DOES_NOT_ENROL: &str =
    "a certificate signing request with a bootstrap proof is an enrolment, and a member does not \
     enrol";

/// What a CSR with neither proof over a Gateway's certificate is answered
/// (CLT-modes-and-gateway-bounds §18).
pub const NEEDS_A_PROOF: &str =
    "a certificate requested through a Gateway needs a renewal proof or a bootstrap proof";

/// Why a certificate request is not signed: `BadRequest`, which the Agent does not retry as it
/// is, or `Unavailable`, a record the Server cannot read or write now, which it retries
/// (SEC-audit-records-chained §5).
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    BadRequest(String),
    Unavailable(String),
}

impl From<String> for Refusal {
    fn from(why: String) -> Self {
        Self::BadRequest(why)
    }
}

/// What a renewal of a twin is told: a certificate whose issuer and serial the register holds
/// under another key (SEC-post-quantum-hybrid §43).
pub const RENEWS_A_TWIN: &str =
    "the certificate this request renews is registered under another key";

/// What a request for an ML-DSA-65 key is told when it renews a classical certificate and is not
/// signed at once (SEC-post-quantum-hybrid §43). The pending queue of moves is deferred to
/// the backlog, so such a move is refused.
pub const MOVE_NOT_AT_ONCE: &str =
    "this Server signs a move to ML-DSA-65 only at once, and this one it does not sign";

/// The refusal of a move whose Host has moved already: found before the signature, or by the
/// register's write when another move of the Host was written meanwhile.
fn moved_already() -> Refusal {
    format!(
        "{MOVE_NOT_AT_ONCE}: {}",
        crate::trust::revocation::HOST_MOVED
    )
    .into()
}

/// What an ML-DSA renewal of an ML-DSA certificate the register does not hold is told
/// (SEC-post-quantum-hybrid §43).
pub const RENEWS_AN_UNREGISTERED_ML_DSA: &str =
    "the ML-DSA certificate this request renews is not in the register of signed certificates";

/// How long an Agent told `Unavailable` waits before it asks again.
pub const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(30);

/// The `ServerToAgent` for a report the Server is momentarily unable to accept — the Baseline's
/// `Unavailable`, which unlike `BadRequest` tells the Agent to **retry later** rather than give up,
/// and with `retry_info` says when. It carries the `instance_uid` of the message it answers, the
/// field a Client and a Gateway route a reply by (SEC-tls13-transports-bounded §46).
pub fn unavailable(instance_uid: &[u8], message: &str) -> ServerToAgent {
    hivevm_opamp::server::protocol::unavailable(
        instance_uid,
        SERVER_CAPABILITIES,
        message,
        RETRY_AFTER,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::time::Clock;
    use crate::fleet::fixtures::*;
    use crate::trust::enrolment::Enrolment;
    use std::sync::Arc;
    use std::time::Duration;

    // ---- An approval records its certificate with its decision
    // (SRV-state-stores-contract-pair §9) ----

    /// A fleet on files in `dir` that enrols: its register, its window and queue, its audit record
    /// in `dir/audit`, and a client CA kept in `dir` across a reopen.
    fn enrolling_fleet(
        dir: &std::path::Path,
    ) -> (
        AppState,
        Arc<Enrolment>,
        Arc<crate::stores::audit_log::AuditLog>,
    ) {
        let (cert_file, key_file) = (dir.join("client-ca.pem"), dir.join("client-ca-key.pem"));
        if !cert_file.exists() {
            let key = rcgen::KeyPair::generate().expect("ca key");
            let mut params = rcgen::CertificateParams::default();
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, "Test Fleet Client CA");
            params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
            let cert = params.self_signed(&key).expect("ca");
            std::fs::write(&cert_file, cert.pem()).expect("ca file");
            std::fs::write(&key_file, key.serialize_pem()).expect("ca key file");
        }
        let ca = crate::trust::ca::ClientCa::from_config(
            &crate::trust::sections::ClientCaConfig {
                cert_file_ml_dsa: None,
                key_file_ml_dsa: None,
                cert_file,
                key_file: Some(key_file),
                key_label: None,
                validity_days: 30,
            },
            true,
        )
        .expect("client CA");
        let clock: Arc<dyn Clock> = Arc::new(crate::clock::SystemClock);
        let enrolment = Arc::new(
            Enrolment::open_on(
                clock.clone(),
                Box::new(crate::stores::fs::FsEnrolmentStore::open(dir)),
            )
            .expect("enrolment"),
        );
        let audit = Arc::new(
            crate::stores::audit_log::AuditLog::start(
                Box::new(crate::stores::fs::FsAuditStore::open(dir).expect("audit")),
                crate::domain::audit::Limits::default(),
                clock,
            )
            .expect("audit"),
        );
        enrolment.set_audit(audit.clone());
        let state = hosted_fleet(dir)
            .with_client_ca(Some(ca))
            .with_enrolment(Some(enrolment.clone()))
            .with_audit(Some(audit.clone()));
        (state, enrolment, audit)
    }

    /// Asks for a certificate for a key of its own under `key`, while the window is open.
    fn enrol(enrolment: &Enrolment, key: &str) {
        let pair = rcgen::KeyPair::generate().expect("key");
        let csr = rcgen::CertificateParams::new(vec!["edge".to_string()])
            .expect("params")
            .serialize_request(&pair)
            .expect("csr")
            .pem()
            .expect("pem");
        assert_eq!(
            enrolment.submit(
                crate::trust::enrolment::Request {
                    csr_pem: csr,
                    subject: String::new(),
                    key_fingerprint: key.to_string(),
                    instance_uid: vec![9; 16],
                },
                crate::trust::enrolment::tests::requester(),
            ),
            crate::trust::enrolment::Submitted::Waiting
        );
    }

    /// What a certificate, PEM, says about itself, as the Server reads it.
    fn read_certificate(pem: &str) -> Result<Facts, String> {
        let der = hivevm_tls::certificates(pem.as_bytes())
            .map_err(|e| crate::trust::error::with_causes(&e))?;
        crate::trust::ca::facts(der.first().ok_or("no certificate")?.as_ref())
    }

    /// The decision `enrolment.json` in `dir` holds on the request `id`.
    fn stored_decision(
        dir: &std::path::Path,
        id: &str,
    ) -> Option<crate::trust::enrolment::Decision> {
        use crate::trust::enrolment::EnrolmentStore;
        crate::stores::fs::FsEnrolmentStore::open(dir)
            .read_back(id)
            .expect("read")
            .expect("held")
            .decision
    }

    /// The register's directory, which refuses a new entry while it may not be written.
    fn writable(dir: &std::path::Path, writable: bool) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            dir.join("certificates"),
            std::fs::Permissions::from_mode(if writable { 0o700 } else { 0o500 }),
        )
        .expect("chmod");
    }

    /// On files the decision is written before the register entry: a decision that cannot be
    /// written registers nothing, and an entry that cannot be written takes the decision back, so
    /// the request waits again with nothing registered, each signature is recorded as rolled back,
    /// and approved again it is signed anew (SRV-state-stores-contract-pair §9).
    /// Verifies: SRV-state-stores-contract-pair
    #[cfg(unix)]
    #[test]
    fn an_approval_on_files_whose_register_entry_fails_takes_its_decision_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, enrolment, audit) = enrolling_fleet(dir.path());
        enrolment.open(600).expect("window");
        enrol(&enrolment, "k1");
        let queue = dir.path().join("enrolment.json");
        crate::stores::fs::testing::refuse(&queue);
        let unwritten = state.approve_enrolment("k1");
        crate::stores::fs::testing::mend(&queue);
        assert!(
            matches!(unwritten, Err(DecisionError::Store(_))),
            "{unwritten:?}"
        );
        assert!(state
            .revocations
            .as_ref()
            .expect("register")
            .issued()
            .is_empty());
        assert_eq!(
            audited_events(&audit, dir.path(), "issuance.undecided").len(),
            1,
            "the signature whose decision was not written"
        );
        writable(dir.path(), false);
        let refused = state.approve_enrolment("k1");
        writable(dir.path(), true);
        assert!(
            matches!(refused, Err(DecisionError::Sign(_))),
            "{refused:?}"
        );
        assert_eq!(
            stored_decision(dir.path(), "k1"),
            None,
            "the decision is taken back"
        );
        assert_eq!(enrolment.pending().len(), 1, "the request waits again");
        let revocations = state.revocations.as_ref().expect("register");
        assert!(revocations.issued().is_empty());
        assert!(revocations.hosts().is_empty(), "no Host minted");

        let serial = state.approve_enrolment("k1").expect("approved again");
        let issued = revocations.issued();
        assert_eq!(issued.len(), 1);
        assert_eq!(issued[0].facts.id.serial, serial);
        assert!(matches!(
            stored_decision(dir.path(), "k1"),
            Some(crate::trust::enrolment::Decision::Approved(_))
        ));
        let undecided = audited_events(&audit, dir.path(), "issuance.undecided");
        assert_eq!(undecided.len(), 2, "{undecided:#?}");
        assert!(undecided
            .iter()
            .all(|entry| entry["outcome"] == "rolled_back"));
    }

    /// The audit lines in `dir/audit` whose event is `event`, once the writer has written them.
    fn audited_events(
        audit: &crate::stores::audit_log::AuditLog,
        dir: &std::path::Path,
        event: &str,
    ) -> Vec<serde_json::Value> {
        assert!(
            audit.drain(Duration::from_secs(10)),
            "the audit record was not written"
        );
        let files = crate::stores::fs::audit_files(&dir.join("audit")).expect("audit files");
        crate::stores::fs::audit_lines(&files)
            .expect("audit lines")
            .into_iter()
            .map(|(_, line)| serde_json::from_str::<serde_json::Value>(&line).expect("json"))
            .filter(|line| line["event"] == event)
            .collect()
    }

    /// The audit record of an approval whose decision was not written still verifies, and names
    /// that signature as undecided by its serial and request, beside the signature of the approval
    /// that was (SRV-state-stores-contract-pair §9).
    /// Verifies: SRV-state-stores-contract-pair
    #[cfg(unix)]
    #[test]
    fn the_audit_record_of_an_approval_that_did_not_commit_verifies_and_names_it_undecided() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, enrolment, audit) = enrolling_fleet(dir.path());
        enrolment.open(600).expect("window");
        enrol(&enrolment, "k1");
        writable(dir.path(), false);
        state.approve_enrolment("k1").expect_err("not registered");
        writable(dir.path(), true);
        let serial = state.approve_enrolment("k1").expect("approved again");

        let signed = audited_events(&audit, dir.path(), "issuance.signed");
        assert_eq!(signed.len(), 2, "{signed:#?}");
        assert!(
            signed.iter().all(|entry| entry["request"] == "k1"),
            "{signed:#?}"
        );
        let undecided = audited_events(&audit, dir.path(), "issuance.undecided");
        assert_eq!(undecided.len(), 1, "{undecided:#?}");
        assert_eq!(undecided[0]["outcome"], "rolled_back");
        assert_eq!(undecided[0]["request"], "k1");
        assert_eq!(undecided[0]["serial"], signed[0]["serial"]);
        assert_ne!(undecided[0]["serial"], serial.as_str());
        assert_eq!(signed[1]["serial"], serial.as_str());
        let (_, verified) =
            crate::stores::fs::verify_audit(&dir.path().join("audit")).expect("read");
        verified.expect("the chain holds");
    }

    /// A decision found at startup whose certificate the register does not hold, as after a crash
    /// between the two writes, is taken back: the request waits again and its signature is
    /// recorded as undecided, while an approval whose certificate is registered stays decided
    /// (SRV-state-stores-contract-pair §9).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_decision_found_at_startup_without_its_register_entry_waits_again() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (lost, kept) = {
            let (state, enrolment, audit) = enrolling_fleet(dir.path());
            enrolment.open(600).expect("window");
            enrol(&enrolment, "lost");
            enrol(&enrolment, "kept");
            let lost = state.approve_enrolment("lost").expect("approve");
            let kept = state.approve_enrolment("kept").expect("approve");
            assert!(audit.close(Duration::from_secs(10)));
            (lost, kept)
        };
        // What a crash after the decision and before the register entry leaves.
        let entry = std::fs::read_dir(dir.path().join("certificates"))
            .expect("register")
            .map(|file| file.expect("file").path())
            .find(|path| path.to_string_lossy().ends_with(&format!("-{lost}.json")))
            .expect("the lost approval's entry");
        std::fs::remove_file(entry).expect("remove");

        let (state, enrolment, audit) = enrolling_fleet(dir.path());
        assert_eq!(
            state.take_back_unregistered_approvals(&read_certificate),
            Ok(1)
        );
        let waiting: Vec<String> = enrolment.pending().into_iter().map(|p| p.id).collect();
        assert_eq!(waiting, ["lost"]);
        assert_eq!(stored_decision(dir.path(), "lost"), None);
        assert!(
            stored_decision(dir.path(), "kept").is_some(),
            "a registered approval stays"
        );
        let undecided = audited_events(&audit, dir.path(), "issuance.undecided");
        assert_eq!(undecided.len(), 1, "{undecided:#?}");
        assert_eq!(undecided[0]["serial"], lost.as_str());
        assert_eq!(undecided[0]["request"], "lost");
        assert_ne!(lost, kept);
        assert_eq!(
            state.take_back_unregistered_approvals(&read_certificate),
            Ok(0),
            "once"
        );
    }

    // ---- A renewal carries on what the register holds, in every build
    // (SEC-post-quantum-hybrid §43) ----

    /// The client CA of a fleet `enrolling_fleet` made.
    fn ca_of(state: &AppState) -> &dyn CertificateSigner {
        state.client_ca.as_deref().expect("client CA")
    }

    /// A certificate the client CA signs for a key of its own, for `host` with `subject`, not yet
    /// in the register, and that key.
    fn signed_for(
        state: &AppState,
        host: &str,
        subject: &SubjectValues,
    ) -> (Signed, rcgen::KeyPair) {
        let key = rcgen::KeyPair::generate().expect("key");
        let csr = rcgen::CertificateParams::new(Vec::<String>::new())
            .expect("params")
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("pem");
        let signed = ca_of(state)
            .sign(&csr, host, subject, UseCase::MemberCsr)
            .expect("sign");
        (signed, key)
    }

    /// Enters `facts` in the register as an approval would, under an `instance_uid` of its own.
    fn register(state: &AppState, facts: Facts, uid: u8) {
        state
            .revocations
            .as_ref()
            .expect("register")
            .record(facts, &[uid; 16], None)
            .expect("registered");
    }

    /// A request for a new key that proves, with `old_key`, the certificate `old_pem`.
    fn renewing(old_pem: &str, old_key: &rcgen::KeyPair) -> String {
        use base64::Engine as _;
        use rcgen::{PublicKeyData as _, SigningKey as _};
        use sha2::{Digest, Sha256};
        let new_key = rcgen::KeyPair::generate().expect("new key");
        let old_der = hivevm_tls::certificates(old_pem.as_bytes()).expect("pem");
        let signature = old_key
            .sign(&fleet_protocol::renewal::statement(&Sha256::digest(
                new_key.subject_public_key_info(),
            )))
            .expect("sign");
        let proof = format!(
            "{}{}",
            fleet_protocol::renewal::URI_PREFIX,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
                fleet_protocol::renewal::encode(
                    old_der.first().expect("one certificate"),
                    &signature
                )
            )
        );
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params
            .subject_alt_names
            .push(rcgen::SanType::URI(proof.try_into().expect("uri")));
        params
            .serialize_request(&new_key)
            .expect("csr")
            .pem()
            .expect("pem")
    }

    /// A request for a new key without a proof, which renews the certificate presented.
    fn plain_request() -> String {
        rcgen::CertificateParams::new(Vec::<String>::new())
            .expect("params")
            .serialize_request(&rcgen::KeyPair::generate().expect("key"))
            .expect("csr")
            .pem()
            .expect("pem")
    }

    /// A twin of `of`: the issuer and serial of `of`, signed with the client CA's key in `dir` as
    /// one who recovered it would, for `host` under a key of its own, and that key.
    fn twin(dir: &std::path::Path, of: &Signed, host: &str) -> (Signed, rcgen::KeyPair) {
        use x509_parser::prelude::FromDer as _;
        let ca_pem = std::fs::read_to_string(dir.join("client-ca.pem")).expect("ca");
        let ca_key = rcgen::KeyPair::from_pem(
            &std::fs::read_to_string(dir.join("client-ca-key.pem")).expect("ca key"),
        )
        .expect("ca key");
        let issuer = rcgen::Issuer::from_ca_cert_pem(&ca_pem, ca_key).expect("issuer");
        let der = hivevm_tls::certificates(of.pem.as_bytes()).expect("pem");
        let (_, cert) = x509_parser::certificate::X509Certificate::from_der(
            der.first().expect("one certificate"),
        )
        .expect("parse");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params.serial_number = Some(rcgen::SerialNumber::from(cert.raw_serial().to_vec()));
        params.subject_alt_names.push(rcgen::SanType::URI(
            format!("{}{host}", fleet_protocol::host::HOST_URI_PREFIX)
                .try_into()
                .expect("uri"),
        ));
        params.extended_key_usages = vec![rcgen::ExtendedKeyUsagePurpose::ClientAuth];
        let key = rcgen::KeyPair::generate().expect("twin key");
        let pem = params.signed_by(&key, &issuer).expect("twin").pem();
        let facts = read_certificate(&pem).expect("facts");
        assert_eq!(facts.id, of.facts.id, "a twin holds the issuer and serial");
        assert_ne!(facts.key_fingerprint, of.facts.key_fingerprint);
        (Signed { pem, facts }, key)
    }

    /// The certificate `signed`, as a connection presents it.
    fn presented(signed: &Signed) -> Presented {
        Presented {
            id: signed.facts.id.clone(),
            host: signed.facts.host.clone(),
            subject_values: signed.facts.subject_values.clone(),
            not_after_ms: signed.facts.not_after_ms,
            key_fingerprint: signed.facts.key_fingerprint.clone(),
        }
    }

    /// A twin, a certificate under a registered issuer and serial with another key, is refused
    /// at its renewal, by its proof and presented, and nothing is signed; the certificate the
    /// register holds still renews.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_renewal_of_a_twin_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, _, _) = enrolling_fleet(dir.path());
        let (real, real_key) = signed_for(&state, "host-real", &organization("Kunde GmbH"));
        register(&state, real.facts.clone(), 1);
        let (twin, twin_key) = twin(dir.path(), &real, "host-real");
        let ca = ca_of(&state);

        let refused = Err(Refusal::BadRequest(RENEWS_A_TWIN.to_string()));
        assert_eq!(
            state
                .renews(ca, &renewing(&twin.pem, &twin_key), None)
                .map(|_| ()),
            refused
        );
        assert_eq!(
            state
                .renews(ca, &plain_request(), Some(&presented(&twin)))
                .map(|_| ()),
            refused
        );
        let (_, host, subject, _) = state
            .renews(ca, &renewing(&real.pem, &real_key), None)
            .expect("the registered certificate renews");
        assert_eq!(host, "host-real");
        assert_eq!(subject, organization("Kunde GmbH"));
        assert_eq!(
            state.revocations.as_ref().expect("register").issued().len(),
            1,
            "nothing signed"
        );
    }

    /// A renewal of a registered certificate carries on the Host and the subject values of its
    /// register entry, not the ones the certificate names, by its proof and presented.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_renewal_carries_on_the_host_and_values_the_register_holds() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, _, _) = enrolling_fleet(dir.path());
        let (signed, key) = signed_for(&state, "host-named", &organization("Named GmbH"));
        let mut entry = signed.facts.clone();
        entry.host = Some("host-registered".to_string());
        entry.subject_values = organization("Registered GmbH");
        register(&state, entry, 1);
        let ca = ca_of(&state);

        for (csr, presented) in [
            (renewing(&signed.pem, &key), None),
            (plain_request(), Some(presented(&signed))),
        ] {
            let (predecessor, host, subject, _) =
                state.renews(ca, &csr, presented.as_ref()).expect("renews");
            assert_eq!(predecessor.as_ref(), Some(&signed.facts.id));
            assert_eq!(host, "host-registered");
            assert_eq!(subject, organization("Registered GmbH"));
        }
    }

    /// A certificate outside the register that names a registered Host renews under the Host
    /// derived from its issuer and serial, by its proof and presented, so it neither lands under
    /// that Host nor counts toward its bound: the Host's own renewal is signed after three such.
    /// Verifies: SEC-post-quantum-hybrid
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_renewal_outside_the_register_lands_under_its_derived_host() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, _, _) = enrolling_fleet(dir.path());
        let revocations = state.revocations.as_ref().expect("register").clone();
        let (own, own_key) = signed_for(&state, "host-h", &SubjectValues::default());
        register(&state, own.facts.clone(), 1);
        let ca = ca_of(&state);
        let live = |name: &str| {
            revocations
                .hosts()
                .into_iter()
                .find(|(host, _, _)| host == name)
                .map_or(0, |(_, _, live)| live)
        };

        for uid in 2..5u8 {
            let (minted, minted_key) = signed_for(&state, "host-h", &organization("Minted"));
            let derived =
                fleet_protocol::host::derived(&minted.facts.id.issuer, &minted.facts.id.serial);
            let presented_path = state
                .renews(ca, &plain_request(), Some(&presented(&minted)))
                .expect("renews");
            assert_eq!(presented_path.1, derived);
            let csr = renewing(&minted.pem, &minted_key);
            let (predecessor, host, subject, use_case) =
                state.renews(ca, &csr, None).expect("renews");
            assert_eq!(host, derived, "never the Host its SAN names");
            assert_eq!(subject, organization("Minted"));
            let renewed = ca.sign(&csr, &host, &subject, use_case).expect("sign");
            state
                .record_issued(&renewed, &[uid; 16], predecessor, None)
                .expect("recorded");
            assert_eq!(live("host-h"), 1, "the Host's count is unchanged");
        }

        let csr = renewing(&own.pem, &own_key);
        let (predecessor, host, subject, use_case) = state.renews(ca, &csr, None).expect("renews");
        assert_eq!(host, "host-h");
        let renewed = ca.sign(&csr, &host, &subject, use_case).expect("sign");
        state
            .record_issued(&renewed, &[1; 16], predecessor, None)
            .expect("the Host's own renewal is signed");
        assert_eq!(live("host-h"), 2);
    }

    /// A register on files that other instances share, as far as one entry goes: what
    /// `elsewhere` holds is what another instance registered, or a store that cannot be read.
    struct Shared {
        files: crate::stores::fs::FsLedgerStore,
        elsewhere: std::sync::Mutex<Result<Option<crate::trust::revocation::Issued>, String>>,
    }

    impl crate::trust::revocation::LedgerStore for Shared {
        fn host_holds(&self, host: &str, issuers: &[String]) -> Result<bool, String> {
            self.files.host_holds(host, issuers)
        }

        fn load(&self) -> Result<crate::trust::revocation::Ledger, String> {
            self.files.load()
        }
        fn read_issued(
            &self,
            id: &CertId,
        ) -> Result<Option<crate::trust::revocation::Issued>, String> {
            let elsewhere = self.elsewhere.lock().expect("lock").clone()?;
            Ok(elsewhere.filter(|entry| &entry.facts.id == id))
        }
        fn put_issued(&self, issued: &crate::trust::revocation::Issued) -> Result<(), String> {
            self.files.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.files.remove_issued(id, now_ms)
        }
        fn add_revocation(
            &self,
            entry: &crate::trust::revocation::Revocation,
            bound: usize,
        ) -> Result<crate::trust::revocation::Added, String> {
            self.files.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.files.remove_revocation(id)
        }
        fn save_hosts(
            &self,
            hosts: &std::collections::BTreeMap<String, crate::trust::revocation::Host>,
        ) -> Result<(), String> {
            self.files.save_hosts(hosts)
        }
    }

    /// The fleet of `enrolling_fleet` on a register `Shared` with other instances, `elsewhere`
    /// what the store answers for one entry this instance does not hold.
    fn on_a_shared_register(
        dir: &std::path::Path,
        elsewhere: Result<Option<crate::trust::revocation::Issued>, String>,
    ) -> AppState {
        let (state, _, _) = enrolling_fleet(dir);
        let store = Shared {
            files: crate::stores::fs::FsLedgerStore::open(dir).expect("ledger"),
            elsewhere: std::sync::Mutex::new(elsewhere),
        };
        state.with_revocations(Some(Arc::new(
            crate::trust::revocation::Revocations::open(
                Box::new(store),
                Arc::new(crate::clock::SystemClock),
                Vec::new(),
            )
            .expect("revocations"),
        )))
    }

    /// A certificate another instance registered a moment ago, which this instance does not
    /// hold yet, is asked of the store: it carries on its register entry's Host, and its twin is
    /// refused. A store that cannot be read is answered `Unavailable`, which the Agent retries,
    /// and nothing is signed: it is never taken for a register without the certificate.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_renewal_asks_a_shared_register_and_waits_while_it_cannot_be_read() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, _, _) = enrolling_fleet(dir.path());
        let (real, real_key) = signed_for(&state, "host-real", &organization("Kunde GmbH"));
        let (twin, twin_key) = twin(dir.path(), &real, "host-real");
        let elsewhere = crate::trust::revocation::Issued {
            facts: real.facts.clone(),
            instance_uid: hex::encode([1; 16]),
            predecessor: None,
            issued_ms: now_ms(),
        };
        drop(state);

        let state = on_a_shared_register(dir.path(), Ok(Some(elsewhere)));
        let ca = ca_of(&state);
        assert!(state
            .revocations
            .as_ref()
            .expect("register")
            .issued_entry(&real.facts.id)
            .is_none());
        let (_, host, subject, _) = state
            .renews(ca, &renewing(&real.pem, &real_key), None)
            .expect("renews");
        assert_eq!(host, "host-real");
        assert_eq!(subject, organization("Kunde GmbH"));
        assert_eq!(
            state
                .renews(ca, &renewing(&twin.pem, &twin_key), None)
                .map(|_| ()),
            Err(Refusal::BadRequest(RENEWS_A_TWIN.to_string()))
        );

        let dir = tempfile::tempdir().expect("tempdir");
        let state = on_a_shared_register(dir.path(), Err("the database is away".to_string()));
        let (minted, minted_key) = signed_for(&state, "host-real", &SubjectValues::default());
        let ca = ca_of(&state);
        for presented in [None, Some(presented(&minted))] {
            let csr = match presented {
                None => renewing(&minted.pem, &minted_key),
                Some(_) => plain_request(),
            };
            assert!(matches!(
                state.renews(ca, &csr, presented.as_ref()),
                Err(Refusal::Unavailable(why)) if why.contains("the database is away")
            ));
        }
    }

    // ---- A Host moves to ML-DSA at once only once, from an approved enrolment
    // (SEC-post-quantum-hybrid §43) ----

    /// The fleet of `enrolling_fleet` whose client CA also holds an ML-DSA CA, kept in `dir`.
    fn moving_fleet(dir: &std::path::Path) -> AppState {
        moving_fleet_enrolling(dir).0
    }

    /// The fleet of [`moving_fleet`], with its enrolment window and queue.
    fn moving_fleet_enrolling(dir: &std::path::Path) -> (AppState, Arc<Enrolment>) {
        let (state, enrolment, _) = enrolling_fleet(dir);
        let ml_dsa = crate::test_support::ml_dsa_pki::MlDsaCa::new("Test Fleet ML-DSA Client CA");
        std::fs::write(dir.join("client-ca-ml-dsa.pem"), &ml_dsa.cert_pem).expect("write");
        std::fs::write(dir.join("client-ca-ml-dsa-key.pem"), &ml_dsa.key_pem).expect("write");
        let ca = crate::trust::ca::ClientCa::from_config(
            &crate::trust::sections::ClientCaConfig {
                cert_file: dir.join("client-ca.pem"),
                key_file: Some(dir.join("client-ca-key.pem")),
                key_label: None,
                validity_days: 30,
                cert_file_ml_dsa: Some(dir.join("client-ca-ml-dsa.pem")),
                key_file_ml_dsa: Some(dir.join("client-ca-ml-dsa-key.pem")),
            },
            true,
        )
        .expect("client CA");
        (state.with_client_ca(Some(ca)), enrolment)
    }

    /// A request for an ML-DSA-65 key that proves, with the classical `key`, the certificate
    /// `pem`, and the new key.
    fn moving_from(pem: &str, key: &rcgen::KeyPair) -> (String, String) {
        use rcgen::SigningKey as _;
        let der = hivevm_tls::certificates(pem.as_bytes()).expect("pem");
        crate::test_support::ml_dsa_pki::renewal_request(der.first().expect("one"), |message| {
            key.sign(message).expect("sign")
        })
    }

    /// A request for an ML-DSA-65 key that proves, with the ML-DSA-65 key `key_pem`, the
    /// certificate `pem`, and the new key.
    fn renewing_ml_dsa(pem: &str, key_pem: &str) -> (String, String) {
        use crate::test_support::ml_dsa_pki;
        let der = hivevm_tls::certificates(pem.as_bytes()).expect("pem");
        ml_dsa_pki::renewal_request(der.first().expect("one"), |message| {
            ml_dsa_pki::ml_dsa_signs(key_pem, message)
        })
    }

    /// What signing `csr` from `uid` answers, as a member's report asks for it.
    fn ask(
        state: &AppState,
        csr: &str,
        presented: Option<&Presented>,
        uid: u8,
    ) -> Result<Signed, Refusal> {
        state.sign_and_record(ca_of(state), csr, &[uid; 16], presented)
    }

    /// Whether `signed` was signed by the ML-DSA client CA.
    fn is_ml_dsa(state: &AppState, signed: &Signed) -> bool {
        ca_of(state).issuer_kind(&signed.facts.id.issuer) == Some(KeyKind::MlDsa65)
    }

    /// A `BadRequest` that begins with `start`.
    fn refused_with(answer: Result<Signed, Refusal>, start: &str) {
        match answer {
            Err(Refusal::BadRequest(why)) => assert!(why.starts_with(start), "{why}"),
            other => panic!("not refused with {start:?}: {other:?}"),
        }
    }

    /// A classical member whose chain the register roots in an approved enrolment moves at once,
    /// by its proof and presented: the ML-DSA client CA signs for its Host, and the register
    /// holds the new certificate with that predecessor and that Host.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_hosts_first_move_from_an_approved_enrolment_is_signed_at_once() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let revocations = state.revocations.as_ref().expect("register").clone();
        let (enrolled, key) = signed_for(&state, "host-m", &organization("Kunde GmbH"));
        register(&state, enrolled.facts.clone(), 1);
        let (csr, _) = moving_from(&enrolled.pem, &key);
        let moved = ask(&state, &csr, None, 1).expect("signed at once");
        assert!(is_ml_dsa(&state, &moved));
        assert_eq!(moved.facts.host.as_deref(), Some("host-m"));
        assert_eq!(moved.facts.subject_values, organization("Kunde GmbH"));
        let entry = revocations
            .issued_entry(&moved.facts.id)
            .expect("registered");
        assert_eq!(entry.predecessor.as_ref(), Some(&enrolled.facts.id));
        assert_eq!(entry.facts.host.as_deref(), Some("host-m"));

        // Without a proof, the certificate presented is the one it renews.
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let (enrolled, _) = signed_for(&state, "host-p", &SubjectValues::default());
        register(&state, enrolled.facts.clone(), 1);
        let (csr, _) = crate::test_support::ml_dsa_pki::request("edge");
        let moved = ask(&state, &csr, Some(&presented(&enrolled)), 1).expect("signed");
        assert!(is_ml_dsa(&state, &moved));
        assert_eq!(moved.facts.host.as_deref(), Some("host-p"));
    }

    /// A move from a certificate the register does not hold, such as one an operator provisioned,
    /// and one from a twin, sign nothing; an ML-DSA request to a Server without an ML-DSA client
    /// CA neither.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_move_from_outside_the_register_or_from_a_twin_signs_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let revocations = state.revocations.as_ref().expect("register").clone();
        let (provisioned, key) = signed_for(&state, "host-o", &SubjectValues::default());
        let (csr, _) = moving_from(&provisioned.pem, &key);
        refused_with(ask(&state, &csr, None, 1), MOVE_NOT_AT_ONCE);
        let (csr, _) = crate::test_support::ml_dsa_pki::request("edge");
        refused_with(
            ask(&state, &csr, Some(&presented(&provisioned)), 1),
            MOVE_NOT_AT_ONCE,
        );

        let (real, _) = signed_for(&state, "host-real", &SubjectValues::default());
        register(&state, real.facts.clone(), 2);
        let (twin, twin_key) = twin(dir.path(), &real, "host-real");
        let (csr, _) = moving_from(&twin.pem, &twin_key);
        refused_with(ask(&state, &csr, None, 3), RENEWS_A_TWIN);
        assert_eq!(revocations.issued().len(), 1, "nothing signed");

        let dir = tempfile::tempdir().expect("tempdir");
        let (classical, _, _) = enrolling_fleet(dir.path());
        let (enrolled, key) = signed_for(&classical, "host-c", &SubjectValues::default());
        register(&classical, enrolled.facts.clone(), 1);
        let (csr, _) = moving_from(&enrolled.pem, &key);
        refused_with(
            ask(&classical, &csr, None, 1),
            crate::trust::ca::NO_ML_DSA_CA,
        );
    }

    /// A certificate minted outside the register, renewed once at once, roots a chain of its own:
    /// its move signs nothing, and leaves the move of the Host its SAN names signed at once.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_move_from_a_minted_certificate_renewed_once_signs_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let (enrolled, enrolled_key) = signed_for(&state, "host-h", &SubjectValues::default());
        register(&state, enrolled.facts.clone(), 1);
        let (minted, minted_key) = signed_for(&state, "host-h", &SubjectValues::default());
        let renewed_key = rcgen::KeyPair::generate().expect("key");
        let renewed = ask(
            &state,
            &renewing_with(&minted.pem, &minted_key, &renewed_key),
            None,
            2,
        )
        .expect("a classical renewal is signed at once");
        assert_ne!(renewed.facts.host.as_deref(), Some("host-h"));
        let (csr, _) = moving_from(&renewed.pem, &renewed_key);
        refused_with(ask(&state, &csr, None, 2), MOVE_NOT_AT_ONCE);
        let (csr, _) = moving_from(&enrolled.pem, &enrolled_key);
        let moved = ask(&state, &csr, None, 1).expect("the Host's own move");
        assert_eq!(moved.facts.host.as_deref(), Some("host-h"));
    }

    /// An adversary with a Host's recovered classical key renews its certificate A to A' and
    /// moves from A': that move is signed. The real host's move from A afterwards signs nothing,
    /// as the Host has moved.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn after_a_move_with_a_recovered_key_the_real_hosts_move_signs_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let (a, a_key) = signed_for(&state, "host-a", &SubjectValues::default());
        register(&state, a.facts.clone(), 1);
        let a_prime_key = rcgen::KeyPair::generate().expect("key");
        let a_prime = ask(
            &state,
            &renewing_with(&a.pem, &a_key, &a_prime_key),
            None,
            2,
        )
        .expect("renewed");
        let (csr, _) = moving_from(&a_prime.pem, &a_prime_key);
        let moved = ask(&state, &csr, None, 2).expect("the adversary's move is signed");
        assert_eq!(moved.facts.host.as_deref(), Some("host-a"));
        let (csr, _) = moving_from(&a.pem, &a_key);
        refused_with(ask(&state, &csr, None, 1), MOVE_NOT_AT_ONCE);
    }

    /// An ML-DSA renewal of an ML-DSA certificate the register holds is signed, its proof checked
    /// with ML-DSA-65 and the chain following it; one of a certificate the register does not hold
    /// signs nothing.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_ml_dsa_renewal_is_signed_only_for_a_registered_certificate() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let revocations = state.revocations.as_ref().expect("register").clone();
        let (enrolled, key) = signed_for(&state, "host-r", &SubjectValues::default());
        register(&state, enrolled.facts.clone(), 1);
        let (csr, moved_key) = moving_from(&enrolled.pem, &key);
        let moved = ask(&state, &csr, None, 1).expect("moved");
        let (csr, _) = renewing_ml_dsa(&moved.pem, &moved_key);
        let renewed = ask(&state, &csr, None, 1).expect("renewed");
        assert!(is_ml_dsa(&state, &renewed));
        let entry = revocations
            .issued_entry(&renewed.facts.id)
            .expect("registered");
        assert_eq!(entry.predecessor.as_ref(), Some(&moved.facts.id));
        assert_eq!(entry.facts.host.as_deref(), Some("host-r"));

        let (request, unregistered_key) = crate::test_support::ml_dsa_pki::request("edge");
        let unregistered = ca_of(&state)
            .sign(
                &request,
                "host-r",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("signed outside the register");
        let (csr, _) = renewing_ml_dsa(&unregistered.pem, &unregistered_key);
        refused_with(ask(&state, &csr, None, 1), RENEWS_AN_UNREGISTERED_ML_DSA);
    }

    /// An enrolment request for an ML-DSA-65 key, once approved, is signed with the ML-DSA client
    /// CA, for the key the queue listed.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_approved_ml_dsa_enrolment_is_signed_by_the_ml_dsa_client_ca() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (state, enrolment) = moving_fleet_enrolling(dir.path());
        enrolment.open(600).expect("window");
        let (csr, _) = crate::test_support::ml_dsa_pki::request("edge");
        let request = crate::trust::ca::enrolment_request(&csr, &[9; 16], true).expect("request");
        let id = request.key_fingerprint.clone();
        assert_eq!(
            enrolment.submit(request, crate::trust::enrolment::tests::requester()),
            crate::trust::enrolment::Submitted::Waiting
        );
        state.approve_enrolment(&id).expect("approved");
        let issued = state.revocations.as_ref().expect("register").issued();
        assert_eq!(issued.len(), 1);
        assert_eq!(
            ca_of(&state).issuer_kind(&issued[0].facts.id.issuer),
            Some(KeyKind::MlDsa65)
        );
        assert_eq!(issued[0].facts.key_fingerprint, id);
    }

    /// A register on files that other instances share, as far as whether a Host holds a
    /// certificate of the issuers asked for: `elsewhere` is what the store answers, which another
    /// instance may have written, or a store that cannot be read.
    struct SharedHosts {
        files: crate::stores::fs::FsLedgerStore,
        elsewhere: std::sync::Mutex<Result<bool, String>>,
    }

    impl crate::trust::revocation::LedgerStore for SharedHosts {
        fn read_issued(
            &self,
            id: &crate::trust::revocation::CertId,
        ) -> Result<Option<crate::trust::revocation::Issued>, String> {
            self.files.read_issued(id)
        }

        fn load(&self) -> Result<crate::trust::revocation::Ledger, String> {
            self.files.load()
        }
        fn host_holds(&self, _host: &str, issuers: &[String]) -> Result<bool, String> {
            assert!(!issuers.is_empty(), "the ML-DSA issuers are asked for");
            self.elsewhere.lock().expect("lock").clone()
        }
        fn put_issued(&self, issued: &crate::trust::revocation::Issued) -> Result<(), String> {
            self.files.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.files.remove_issued(id, now_ms)
        }
        fn add_revocation(
            &self,
            entry: &crate::trust::revocation::Revocation,
            bound: usize,
        ) -> Result<crate::trust::revocation::Added, String> {
            self.files.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.files.remove_revocation(id)
        }
        fn save_hosts(
            &self,
            hosts: &std::collections::BTreeMap<String, crate::trust::revocation::Host>,
        ) -> Result<(), String> {
            self.files.save_hosts(hosts)
        }
    }

    /// A move asks a shared register whether its Host has moved on another instance: a Host the
    /// store holds an ML-DSA certificate of signs nothing, and a store that cannot be read is
    /// answered `Unavailable`, which the Agent retries, and signs nothing either.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_move_asks_a_shared_register_whether_its_host_has_moved() {
        let dir = tempfile::tempdir().expect("tempdir");
        let ml_dsa_ca = |dir: &std::path::Path| {
            let pem = std::fs::read_to_string(dir.join("client-ca-ml-dsa.pem")).expect("read");
            let der = hivevm_tls::certificates(pem.as_bytes()).expect("pem");
            let facts = crate::trust::ca::facts(der[0].as_ref()).expect("facts");
            crate::trust::revocation::Authority {
                role: "client".to_string(),
                subject: facts.id.issuer,
                name: facts.issuer_name,
            }
        };
        for (case, (elsewhere, answer)) in [
            (Ok(true), Some(Refusal::BadRequest(String::new()))),
            (
                Err("the database is down".to_string()),
                Some(Refusal::Unavailable(String::new())),
            ),
            (Ok(false), None),
        ]
        .into_iter()
        .enumerate()
        {
            let signs = answer.is_none();
            let dir = dir.path().join(case.to_string());
            std::fs::create_dir_all(&dir).expect("dir");
            let state = moving_fleet(&dir);
            let store = SharedHosts {
                files: crate::stores::fs::FsLedgerStore::open(&dir).expect("ledger"),
                elsewhere: std::sync::Mutex::new(elsewhere),
            };
            let state = state.with_revocations(Some(Arc::new(
                crate::trust::revocation::Revocations::open(
                    Box::new(store),
                    Arc::new(crate::clock::SystemClock),
                    vec![ml_dsa_ca(&dir)],
                )
                .expect("revocations"),
            )));
            let (enrolled, key) = signed_for(&state, "host-s", &SubjectValues::default());
            register(&state, enrolled.facts.clone(), 1);
            let (csr, _) = moving_from(&enrolled.pem, &key);
            let asked = ask(&state, &csr, None, 1);
            match (asked, answer) {
                (Err(Refusal::BadRequest(why)), Some(Refusal::BadRequest(_))) => {
                    assert!(why.ends_with("its Host has moved already"), "{why}");
                }
                (Err(Refusal::Unavailable(why)), Some(Refusal::Unavailable(_))) => {
                    assert!(why.contains("the database is down"), "{why}");
                }
                (Ok(moved), None) => assert!(is_ml_dsa(&state, &moved)),
                (other, expected) => panic!("{other:?}, not {expected:?}"),
            }
            let issued = state.revocations.as_ref().expect("register").issued();
            assert_eq!(issued.len(), if signs { 2 } else { 1 }, "signed only then");
        }
    }

    /// A register on files whose check of a Host waits until two moves have each asked it, and
    /// then answers that no other instance holds one: so every move passes the check before any
    /// is written, the window two moves of one Host at once could each pass. A move that never
    /// asks fails the test rather than hanging it.
    struct Racing {
        files: crate::stores::fs::FsLedgerStore,
        /// How many moves have asked.
        asked: std::sync::Mutex<usize>,
        racers: std::sync::Condvar,
    }

    impl crate::trust::revocation::LedgerStore for Racing {
        fn read_issued(
            &self,
            id: &crate::trust::revocation::CertId,
        ) -> Result<Option<crate::trust::revocation::Issued>, String> {
            self.files.read_issued(id)
        }
        fn load(&self) -> Result<crate::trust::revocation::Ledger, String> {
            self.files.load()
        }
        fn host_holds(&self, _host: &str, _issuers: &[String]) -> Result<bool, String> {
            let mut asked = self.asked.lock().expect("racers");
            *asked += 1;
            self.racers.notify_all();
            // A move that fails before it asks fails the test instead of hanging it.
            // timed: a bound on the wait for the other move, never reached while both ask.
            let bound = std::time::Duration::from_secs(30);
            let (_asked, waited) = self
                .racers
                .wait_timeout_while(asked, bound, |asked| *asked < 2)
                .expect("racers");
            assert!(!waited.timed_out(), "the other move never checked the Host");
            Ok(false)
        }
        fn put_issued(&self, issued: &crate::trust::revocation::Issued) -> Result<(), String> {
            self.files.put_issued(issued)
        }
        fn remove_issued(&self, id: &CertId, now_ms: u64) -> Result<bool, String> {
            self.files.remove_issued(id, now_ms)
        }
        fn add_revocation(
            &self,
            entry: &crate::trust::revocation::Revocation,
            bound: usize,
        ) -> Result<crate::trust::revocation::Added, String> {
            self.files.add_revocation(entry, bound)
        }
        fn remove_revocation(&self, id: &str) -> Result<bool, String> {
            self.files.remove_revocation(id)
        }
        fn save_hosts(
            &self,
            hosts: &std::collections::BTreeMap<String, crate::trust::revocation::Host>,
        ) -> Result<(), String> {
            self.files.save_hosts(hosts)
        }
    }

    /// Two moves of one Host at once, each past the check that the Host has not moved, sign one
    /// certificate the register holds: the register asks again in its write, and the other move
    /// is refused as one whose Host has moved already.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn two_moves_of_one_host_at_once_register_one() {
        let dir = tempfile::tempdir().expect("tempdir");
        let state = moving_fleet(dir.path());
        let pem = std::fs::read_to_string(dir.path().join("client-ca-ml-dsa.pem")).expect("read");
        let der = hivevm_tls::certificates(pem.as_bytes()).expect("pem");
        let facts = crate::trust::ca::facts(der[0].as_ref()).expect("facts");
        let store = Racing {
            files: crate::stores::fs::FsLedgerStore::open(dir.path()).expect("ledger"),
            asked: std::sync::Mutex::new(0),
            racers: std::sync::Condvar::new(),
        };
        let state = state.with_revocations(Some(Arc::new(
            crate::trust::revocation::Revocations::open(
                Box::new(store),
                Arc::new(crate::clock::SystemClock),
                vec![crate::trust::revocation::Authority {
                    role: "client".to_string(),
                    subject: facts.id.issuer,
                    name: facts.issuer_name,
                }],
            )
            .expect("revocations"),
        )));
        let (enrolled, key) = signed_for(&state, "host-r", &SubjectValues::default());
        register(&state, enrolled.facts.clone(), 1);
        let (first, _) = moving_from(&enrolled.pem, &key);
        let (second, _) = moving_from(&enrolled.pem, &key);
        let answers: Vec<_> = std::thread::scope(|scope| {
            let asks: Vec<_> = [&first, &second]
                .into_iter()
                .map(|csr| scope.spawn(|| ask(&state, csr, None, 1)))
                .collect();
            asks.into_iter()
                .map(|ask| ask.join().expect("the move ends"))
                .collect()
        });
        let signed: Vec<_> = answers
            .iter()
            .filter_map(|answer| answer.as_ref().ok())
            .collect();
        assert_eq!(signed.len(), 1, "one move signed: {answers:?}");
        assert!(is_ml_dsa(&state, signed[0]));
        let refused = answers
            .into_iter()
            .find(Result::is_err)
            .expect("one refused");
        refused_with(refused, MOVE_NOT_AT_ONCE);
        let issued = state.revocations.as_ref().expect("register").issued();
        assert_eq!(issued.len(), 2, "the enrolment and one move");
    }

    /// A request for `new_key` that proves, with `old_key`, the certificate `old_pem`.
    fn renewing_with(old_pem: &str, old_key: &rcgen::KeyPair, new_key: &rcgen::KeyPair) -> String {
        use base64::Engine as _;
        use rcgen::{PublicKeyData as _, SigningKey as _};
        use sha2::{Digest, Sha256};
        let old_der = hivevm_tls::certificates(old_pem.as_bytes()).expect("pem");
        let signature = old_key
            .sign(&fleet_protocol::renewal::statement(&Sha256::digest(
                new_key.subject_public_key_info(),
            )))
            .expect("sign");
        let proof = format!(
            "{}{}",
            fleet_protocol::renewal::URI_PREFIX,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
                fleet_protocol::renewal::encode(
                    old_der.first().expect("one certificate"),
                    &signature
                )
            )
        );
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params
            .subject_alt_names
            .push(rcgen::SanType::URI(proof.try_into().expect("uri")));
        params
            .serialize_request(new_key)
            .expect("csr")
            .pem()
            .expect("pem")
    }
}
