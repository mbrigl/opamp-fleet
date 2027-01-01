//! The Server as a local certificate authority (SEC-admission-bootstrap-ca-optional).
//!
//! The Baseline's CSR flow lets an Agent keep its private key and ask for a certificate over the
//! connection it already has: it sends a PEM certificate signing request, and the Server "creates a
//! client certificate … either by issuing a self-signed certificate (acting as a local CA) or
//! proxies the CSR to a CA". This is the first of those; proxying to an external CA is future work
//! and would sit behind the same `[client_ca]` seam.
//!
//! Nothing here decides *who* may enrol. A CSR from an Agent holding a certificate of the client
//! CA is a renewal and is signed at once; a CSR on an enrolment connection waits until an operator
//! approves it ([`crate::trust::enrolment`], SEC-admission-bootstrap-ca-optional).

use fleet_protocol::csr::Proof;
use fleet_protocol::host::HOST_URI_PREFIX;
use hivevm_pki::issue::{self, Role, CLOCK_SKEW};
use rcgen::{CertificateSigningRequestParams, Issuer, KeyPair, SanType};
use x509_parser::prelude::{FromDer, X509Certificate};
use zeroize::Zeroizing;

pub use crate::trust::pkcs11::UseCase;
use crate::trust::revocation::{CertId, Facts, Signed, SubjectValues};
use crate::trust::sections::ClientCaConfig;
use crate::trust::signing::KeyKind;

/// The issuing authority, loaded once at startup. Holding it parsed is what makes `AppState`'s
/// capability honest: `AcceptsConnectionSettingsRequest` is declared only while this exists.
pub struct ClientCa {
    issuer: Issuer<'static, CaKey>,
    /// The CA's own certificate, DER: what a renewal proof's certificate may be signed by.
    ca_der: Vec<u8>,
    /// The other CAs of `[tls] client_ca_file`, DER: a renewal proof's certificate may be signed
    /// by any of them, so a host renews across a move to new CA keys
    /// (SEC-admission-bootstrap-ca-optional §40).
    trusted: Vec<Vec<u8>>,
    /// The common name every certificate it signs carries, derived from the CA's
    /// (OPS-operator-program-fleetctl §19).
    leaf_name: String,
    validity_days: u32,
    /// A life shorter than a day, in place of `validity_days` — what a test of renewal waits out.
    validity: Option<time::Duration>,
    /// The ML-DSA client CA, which signs a request for an ML-DSA-65 key
    /// (SEC-post-quantum-hybrid §33, §43).
    ml_dsa: Option<MlDsaCa>,
    /// Whether the build signs ML-DSA-65, as [`hivevm_tls::ml_dsa::available`] answers: without
    /// it no request and no CA is told apart as ML-DSA by its algorithm
    /// (SEC-post-quantum-hybrid §5).
    ml_dsa_65: bool,
    /// The kind of every CA it knows — its own and those of `client_ca_file` — by the hash of
    /// its subject.
    kinds: Vec<(String, KeyKind)>,
}

/// The ML-DSA client CA and the common name its certificates carry.
struct MlDsaCa {
    authority: hivevm_pki::ml_dsa::Authority,
    leaf_name: String,
}

impl MlDsaCa {
    /// The pair `[client_ca] cert_file_ml_dsa` and `key_file_ml_dsa` names
    /// (SEC-post-quantum-hybrid §34, §35): refused, naming the keys, unless the key is
    /// ML-DSA-65 and the certificate's.
    fn load(cert_file: &std::path::Path, key_file: &std::path::Path) -> Result<Self, String> {
        use hivevm_pki::key::Key;
        let der = first_certificate(cert_file)?;
        let pem = Zeroizing::new(
            std::fs::read_to_string(key_file)
                .map_err(|e| format!("cannot read {}: {e}", key_file.display()))?,
        );
        let key = match Key::from_pem(&pem)
            .map_err(|e| crate::trust::error::with_causes(&e))
            .map_err(|e| format!("[client_ca] key_file_ml_dsa {}: {e}", key_file.display()))?
        {
            Key::MlDsa65(key) => key,
            Key::Classical(_) => {
                return Err(format!(
                    "[client_ca] key_file_ml_dsa {} holds no ML-DSA-65 key",
                    key_file.display()
                ))
            }
        };
        let authority = hivevm_pki::ml_dsa::Authority::new(&der, key)
            .map_err(|e| crate::trust::error::with_causes(&e))
            .map_err(|e| {
                format!(
                    "[client_ca] key_file_ml_dsa {} does not sign with cert_file_ml_dsa {}: {e}",
                    key_file.display(),
                    cert_file.display()
                )
            })?;
        let leaf_name = leaf_name(cert_file, &der)?;
        Ok(MlDsaCa {
            authority,
            leaf_name,
        })
    }
}

/// The kind of the CA certificate `der` and the hash of its subject, as a [`CertId`] names its
/// issuer; `None` when it does not parse. Without ML-DSA-65 (`ml_dsa_65`) every CA is classical,
/// whatever its algorithm (SEC-post-quantum-hybrid §5).
fn kind_of_ca(der: &[u8], ml_dsa_65: bool) -> Option<(String, KeyKind)> {
    let (_, certificate) = X509Certificate::from_der(der).ok()?;
    let issuer = hivevm_pki::name_hash(certificate.subject().as_raw());
    if ml_dsa_65
        && hivevm_pki::ml_dsa::names_ml_dsa_65(
            &certificate.public_key().algorithm.algorithm.to_id_string(),
        )
    {
        return Some((issuer, KeyKind::MlDsa65));
    }
    Some((issuer, KeyKind::Classical))
}

/// What a request for an ML-DSA-65 key is answered on a Server without an ML-DSA client CA
/// (SEC-post-quantum-hybrid §43).
pub const NO_ML_DSA_CA: &str = "the request is for an ML-DSA-65 key, and this Server has no \
     ML-DSA client CA to sign it ([client_ca] cert_file_ml_dsa and key_file_ml_dsa)";

impl ClientCa {
    /// Loads the CA from `[client_ca]`, its key from a file. Either file being unreadable, or a key
    /// that is not PKCS#8, fails startup rather than the first enrolment
    /// (DEV-programs-run-on-tokio-axum), and so does a CA whose name gives its certificates a
    /// common name longer than 64 characters (OPS-operator-program-fleetctl §19). Whether the key
    /// belongs to the certificate is not checked here.
    ///
    /// # Errors
    /// As [`from_config_on`](Self::from_config_on).
    pub fn from_config(config: &ClientCaConfig, ml_dsa_65: bool) -> Result<Self, String> {
        Self::from_config_on(config, None, ml_dsa_65)
    }

    /// The client CA as the Server signs with it: loaded from `[client_ca]`, its key from a file
    /// or from `token`, and accepting a renewal proof from any CA of `tls`'s `client_ca_file`, so
    /// a host renews across a move to new CA keys
    /// (SEC-admission-bootstrap-ca-optional §40). `ml_dsa_65` is whether the build signs
    /// ML-DSA-65, as [`hivevm_tls::ml_dsa::available`] answers.
    ///
    /// # Errors
    /// As [`from_config_on`](Self::from_config_on), and naming the file when `client_ca_file`
    /// cannot be read or holds no certificate.
    pub fn for_server(
        config: &ClientCaConfig,
        tls: &crate::trust::sections::TlsConfig,
        token: Option<&std::sync::Arc<crate::trust::pkcs11::Token>>,
        ml_dsa_65: bool,
    ) -> Result<Self, String> {
        let members = match &tls.client_ca_file {
            Some(file) => {
                let pem = std::fs::read(file)
                    .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
                let certificates = hivevm_tls::certificates(&pem)
                    .map_err(|e| crate::trust::error::with_causes(&e))
                    .map_err(|e| format!("cannot read {}: {e}", file.display()))?;
                if certificates.is_empty() {
                    return Err(format!("{} holds no certificate", file.display()));
                }
                certificates
                    .iter()
                    .map(|der| der.as_ref().to_vec())
                    .collect()
            }
            None => Vec::new(),
        };
        let ca = Self::from_config_on(config, token, ml_dsa_65)?;
        // While [client_ca] names its ML-DSA pair, client_ca_file holds every CA it signs with; a
        // configuration without the pair starts as before (SEC-post-quantum-hybrid §35).
        if let (Some(ml_dsa), Some(file)) = (&ca.ml_dsa, &tls.client_ca_file) {
            for (key, path, der) in [
                (
                    "[client_ca] cert_file",
                    &config.cert_file,
                    ca.ca_der.as_slice(),
                ),
                (
                    "[client_ca] cert_file_ml_dsa",
                    config
                        .cert_file_ml_dsa
                        .as_ref()
                        .unwrap_or(&config.cert_file),
                    ml_dsa.authority.certificate(),
                ),
            ] {
                if !members
                    .iter()
                    .any(|member: &Vec<u8>| member.as_slice() == der)
                {
                    return Err(format!(
                        "{key} {} is not in [tls] client_ca_file {} — while [client_ca] names \
                         its ML-DSA pair, client_ca_file holds every CA it signs with",
                        path.display(),
                        file.display()
                    ));
                }
            }
        }
        Ok(ca.trusting(members))
    }

    /// Loads the CA from `[client_ca]`, its key from `key_file` or, by `key_label`, from `token`.
    /// Its ML-DSA pair loads only where `ml_dsa_65` says the build signs ML-DSA-65; without it
    /// either key of the pair is refused, naming the feature (SEC-post-quantum-hybrid §5).
    ///
    /// # Errors
    /// As [`from_config`](Self::from_config), and naming the key when the token holds no such key
    /// or none is open.
    pub fn from_config_on(
        config: &ClientCaConfig,
        token: Option<&std::sync::Arc<crate::trust::pkcs11::Token>>,
        ml_dsa_65: bool,
    ) -> Result<Self, String> {
        let ca_der = first_certificate(&config.cert_file)?;
        let key = CaKey::load(
            ("[client_ca] key_file", config.key_file.as_deref()),
            ("[client_ca] key_label", config.key_label.as_deref()),
            token,
        )?;
        let issuer = authority(&config.cert_file, &ca_der, key)?;
        let leaf_name = leaf_name(&config.cert_file, &ca_der)?;
        // The configuration's check refuses these first; a caller that skips it is refused
        // here, naming the key that is set.
        for (key, named) in [
            (
                "[client_ca] cert_file_ml_dsa",
                config.cert_file_ml_dsa.is_some(),
            ),
            (
                "[client_ca] key_file_ml_dsa",
                config.key_file_ml_dsa.is_some(),
            ),
        ] {
            if named && !ml_dsa_65 {
                return Err(crate::trust::sections::ml_dsa_needs_the_feature(key));
            }
        }
        let ml_dsa = config
            .ml_dsa_pair()?
            .map(|(cert, key)| MlDsaCa::load(cert, key))
            .transpose()?;
        let mut ca = ClientCa {
            issuer,
            ca_der,
            trusted: Vec::new(),
            leaf_name,
            validity_days: config.validity_days,
            validity: None,
            ml_dsa,
            ml_dsa_65,
            kinds: Vec::new(),
        };
        ca.kinds = ca.known_kinds();
        Ok(ca)
    }

    /// The certificates of the CAs it signs with, DER.
    fn own_cas(&self) -> Vec<&[u8]> {
        let mut own = vec![self.ca_der.as_slice()];
        own.extend(
            self.ml_dsa
                .as_ref()
                .map(|ml_dsa| ml_dsa.authority.certificate()),
        );
        own
    }

    /// The kind of every CA it knows, by the hash of its subject.
    fn known_kinds(&self) -> Vec<(String, KeyKind)> {
        self.own_cas()
            .into_iter()
            .chain(self.trusted.iter().map(Vec::as_slice))
            .filter_map(|der| kind_of_ca(der, self.ml_dsa_65))
            .collect()
    }

    /// The kind of the key `csr_pem` asks to be certified, when this CA signs that kind
    /// (SEC-post-quantum-hybrid §43).
    ///
    /// # Errors
    /// Returns the `BadRequest` text for a request that does not parse, one for an ML-DSA-44 or
    /// ML-DSA-87 key, and one for an ML-DSA-65 key without an ML-DSA client CA.
    pub fn requested_kind(&self, csr_pem: &str) -> Result<KeyKind, String> {
        match read_request(csr_pem, self.ml_dsa_65)?.1 {
            Request::Classical(_) => Ok(KeyKind::Classical),
            Request::MlDsa(_) if self.ml_dsa.is_some() => Ok(KeyKind::MlDsa65),
            Request::MlDsa(_) => Err(NO_ML_DSA_CA.to_string()),
        }
    }

    /// The kind of the CA whose subject hashes to `issuer`, when it knows it.
    #[must_use]
    pub fn issuer_kind(&self, issuer: &str) -> Option<KeyKind> {
        self.kinds
            .iter()
            .find(|(known, _)| known == issuer)
            .map(|(_, kind)| *kind)
    }

    /// Signs an Agent's CSR and returns the issued certificate as PEM.
    ///
    /// The subject is the Server's, not the request's: the six values `subject` names — copied by
    /// the caller from the bootstrap certificate an approval reads or the certificate a renewal
    /// renews (CLT-modes-and-gateway-bounds §23 and SEC-enrolment-bootstrap-or-token §18) — and the
    /// common name derived from the CA's (SEC-enrolment-bootstrap-or-token §17), so no
    /// self-asserted text reaches a signed certificate. The signed certificate must carry exactly
    /// those values, or nothing is handed out. Nor is it bound to anything the Agent reports.
    /// Binding a certificate to an `instance_uid` would mean it dies the moment the Server re-keys
    /// that Agent through `AgentIdentification` — an outage of the Server's own making
    /// (SEC-admission-bootstrap-ca-optional).
    ///
    /// What the request may *not* dictate either is the shape of the certificate. `rcgen` carries
    /// the CSR's `basicConstraints`, `keyUsage`, `extendedKeyUsage`, and SANs into the signed
    /// output, so a request asking for `CA:TRUE` would otherwise be handed a certificate that
    /// chains to the fleet CA and can mint more — a privilege this Server never means to grant.
    /// Enrolment issues one thing only: a client-authentication leaf. So the constraints are
    /// overwritten here rather than trusted from the request — forced to a non-CA cert with
    /// `clientAuth` and a plain signing key usage, and any requested SANs dropped, before it is
    /// signed.
    ///
    /// # Errors
    /// A request that cannot be parsed, or that this CA cannot sign, is an error the caller turns
    /// into the Baseline's `ServerErrorResponse` of type `BadRequest`.
    pub fn sign(
        &self,
        csr_pem: &str,
        host: &str,
        subject: &SubjectValues,
        use_case: UseCase,
    ) -> Result<Signed, String> {
        match read_request(csr_pem, self.ml_dsa_65)?.1 {
            Request::Classical(request) => self.sign_classical(*request, host, subject, use_case),
            Request::MlDsa(request) => self.sign_ml_dsa(request, host, subject),
        }
    }

    /// How far a new certificate's life starts before now, and when it ends.
    fn life(&self) -> Result<(time::Duration, time::OffsetDateTime), String> {
        // The life starts now, less a few minutes for clocks that disagree: a start in the past
        // would put a fresh certificate into its renewal window at once
        // (SEC-admission-bootstrap-ca-optional §10), and would lengthen what a stolen one is good
        // for. A life shorter than the skew allowance keeps a tenth of itself as its allowance, or
        // it would start out in its renewal window.
        let skew = match self.validity {
            Some(validity) => {
                let tenth: time::Duration = validity / 10_i32;
                tenth.min(CLOCK_SKEW)
            }
            None => CLOCK_SKEW,
        };
        let not_after = match self.validity {
            Some(validity) => time::OffsetDateTime::now_utc() + validity,
            None => not_after(self.validity_days)?,
        };
        Ok((skew, not_after))
    }

    /// Signs a request for an ML-DSA-65 key with the ML-DSA client CA, in the shape a classical
    /// one gets: the carried values and the CA's common name, a client-authentication leaf with a
    /// serial of its own, and the host as its one name (SEC-post-quantum-hybrid §43). An
    /// ML-DSA key is a file, so no token entry is written.
    fn sign_ml_dsa(
        &self,
        request: hivevm_pki::ml_dsa::Request,
        host: &str,
        subject: &SubjectValues,
    ) -> Result<Signed, String> {
        use hivevm_pki::ml_dsa::AltName;
        let ca = self.ml_dsa.as_ref().ok_or(NO_ML_DSA_CA)?;
        let (skew, not_after) = self.life()?;
        let uri = AltName::Uri(format!("{HOST_URI_PREFIX}{host}"));
        uri.encodable().map_err(|e| {
            format!(
                "cannot name the host {host:?}: {}",
                crate::trust::error::with_causes(&e)
            )
        })?;
        let der = ca
            .authority
            .issue(hivevm_pki::ml_dsa::Leaf {
                role: Role::Client,
                subject: ml_dsa_subject(&crate::trust::bootstrap::carried_attributes(
                    subject,
                    &ca.leaf_name,
                ))?,
                names: vec![uri],
                key: request.key,
                skew: std::time::Duration::try_from(skew).unwrap_or_default(),
                not_after: not_after.into(),
            })
            .map_err(|e| crate::trust::error::with_causes(&e))?;
        let facts = facts(&der)?;
        // Exactly the values carried over, and no others (SEC-enrolment-bootstrap-or-token §18).
        if facts.subject_values != *subject {
            return Err(
                "the signed certificate does not carry the subject values it was issued with"
                    .to_string(),
            );
        }
        let pem = hivevm_pki::ml_dsa::certificate_pem(&der)
            .map_err(|e| crate::trust::error::with_causes(&e))?;
        Ok(Signed { facts, pem })
    }

    /// Signs a request for a classical key with the classical client CA.
    fn sign_classical(
        &self,
        mut request: CertificateSigningRequestParams,
        host: &str,
        subject: &SubjectValues,
        use_case: UseCase,
    ) -> Result<Signed, String> {
        let (skew, not_after) = self.life()?;
        request.params.not_before = time::OffsetDateTime::now_utc() - skew;
        request.params.not_after = not_after;
        // Never trust the request for the certificate's name: the values carried over, and its
        // role as the CA names it.
        request.params.distinguished_name = distinguished_name(
            &crate::trust::bootstrap::carried_attributes(subject, &self.leaf_name),
        )?;
        // Never trust the request for the certificate's powers: force a client-auth leaf, with a
        // serial of its own, so two certificates from one key are two revocable things
        // (SEC-admission-bootstrap-ca-optional §26). rcgen would derive the serial from the key.
        issue::leaf(&mut request.params, Role::Client)
            .map_err(|e| crate::trust::error::with_causes(&e))?;
        // None of the request's names — one could name another host. The one name this Server
        // puts in is the host the certificate is issued to (SEC-enrolment-bootstrap-or-token §17),
        // which a renewal carries on.
        request.params.subject_alt_names.clear();
        request.params.subject_alt_names.push(SanType::URI(
            format!("{HOST_URI_PREFIX}{host}")
                .try_into()
                .map_err(|e| format!("cannot name the host {host:?}: {e}"))?,
        ));
        // A token key signs only with a place for its entry held in the record
        // (SEC-admission-bootstrap-ca-optional §38).
        let permit = self.issuer.key().reserve()?;
        let certificate = request
            .signed_by(&self.issuer)
            .map_err(|e| format!("cannot sign the certificate signing request: {e}"))?;
        // The entry is written before anything else can fail, naming what the certificate says
        // of itself where it reads.
        let facts = facts(certificate.der());
        self.issuer
            .key()
            .audit(permit, facts.as_ref().ok().map(|facts| &facts.id), use_case);
        let facts = facts?;
        // Exactly the values carried over, and no others (SEC-enrolment-bootstrap-or-token §18).
        if facts.subject_values != *subject {
            return Err(
                "the signed certificate does not carry the subject values it was \
                        issued with"
                    .to_string(),
            );
        }
        Ok(Signed {
            facts,
            pem: certificate.pem(),
        })
    }

    /// Issues certificates that live `validity` instead of `validity_days` — seconds, for a test
    /// that watches renewal happen before expiry (SEC-admission-bootstrap-ca-optional §8).
    #[must_use]
    pub fn with_validity(mut self, validity: time::Duration) -> Self {
        self.validity = Some(validity);
        self
    }

    /// Accepts a renewal proof whose certificate any of `cas` (DER) signed, as well as its own:
    /// the CAs of `[tls] client_ca_file`, which during a move to new CA keys name the old CA beside
    /// the new
    /// (SEC-admission-bootstrap-ca-optional §40).
    #[must_use]
    pub fn trusting(mut self, cas: Vec<Vec<u8>>) -> Self {
        self.trusted = cas;
        self.kinds = self.known_kinds();
        self
    }

    /// The label of the CA's key on the token, or `None` for a key file.
    #[must_use]
    pub fn key_label(&self) -> Option<&str> {
        self.issuer.key().label()
    }

    /// The certificate a CSR proves it renews, when it carries a renewal proof
    /// (CLT-modes-and-gateway-bounds §18): the proof's certificate must have been signed by this CA
    /// and be valid now, and its key must have signed the request's new key. `Ok(None)` for a
    /// request that carries no proof.
    ///
    /// # Errors
    /// Returns the `BadRequest` text for a proof that does not hold.
    pub fn renewal_proof(&self, csr_pem: &str) -> Result<Option<Facts>, String> {
        use base64::Engine as _;
        use sha2::{Digest, Sha256};
        // The proof and the key it covers come from the one request this CSR is
        // (CLT-modes-and-gateway-bounds §18), and so does the key `sign` certifies.
        let (csr_der, _) = read_request(csr_pem, self.ml_dsa_65)?;
        // Neither proof stands beside the other (CLT-modes-and-gateway-bounds §21).
        let Some(encoded) = fleet_protocol::csr::proof(&csr_der, Proof::Renewal)
            .map_err(|e| crate::trust::error::with_causes(&e))?
        else {
            return Ok(None);
        };
        let refused = |why: &str| format!("the renewal proof does not hold: {why}");
        let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| refused("it is not base64url"))?;
        let (old_der, signature) = fleet_protocol::renewal::decode(&content)
            .ok_or_else(|| refused("it does not parse"))?;
        let (_, old) = X509Certificate::from_der(old_der)
            .map_err(|_| refused("its certificate does not parse"))?;
        // Issued directly by a CA of client_ca_file, named as its issuer and signed with its key,
        // and a client-authentication leaf: what the handshake admits as a member, and nothing
        // else a CA there issued.
        let issued = self
            .own_cas()
            .into_iter()
            .chain(self.trusted.iter().map(Vec::as_slice))
            .filter_map(|der| hivevm_pki::read::Ca::of(der).ok())
            .any(|ca| ca.issued(&old));
        if !issued {
            return Err(refused("its certificate was not issued by this CA"));
        }
        if !crate::trust::ca::is_client_auth_leaf(&old) {
            return Err(refused("its certificate is no client-authentication leaf"));
        }
        if !old.validity().is_valid() {
            return Err(refused("its certificate is not valid now"));
        }
        let new_key = Sha256::digest(requested_key(&csr_der)?);
        let statement = fleet_protocol::renewal::statement(&new_key);
        hivevm_pki::read::verify(old.public_key(), &statement, signature)
            .map_err(|_| refused("its signature does not verify with the certificate's key"))?;
        facts(old_der).map(Some)
    }

    pub fn validity_days(&self) -> u32 {
        self.validity_days
    }
}

/// The bootstrap certificate (DER) a CSR proves it enrols with, when it carries a bootstrap proof
/// (CLT-modes-and-gateway-bounds §20 and §21): the certificate must be valid now, and its key must
/// have signed the request's own key. Which CA issued it and whether it is revoked are the caller's
/// to check, against `[enrolment]` and the register. `Ok(None)` for a request that carries no
/// proof.
///
/// # Errors
/// Returns the `BadRequest` text for a proof that does not hold, and for a request that carries a
/// renewal proof beside it.
pub fn bootstrap_proof(csr_pem: &str) -> Result<Option<Vec<u8>>, String> {
    use base64::Engine as _;
    use sha2::{Digest, Sha256};
    let csr_der = hivevm_pki::csr::der(csr_pem.as_bytes())
        .map_err(|e| crate::trust::error::with_causes(&e))?;
    let Some(encoded) = fleet_protocol::csr::proof(&csr_der, Proof::Bootstrap)
        .map_err(|e| crate::trust::error::with_causes(&e))?
    else {
        return Ok(None);
    };
    let refused = |why: &str| format!("the bootstrap proof does not hold: {why}");
    let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| refused("it is not base64url"))?;
    let (der, signature) = fleet_protocol::bootstrap_proof::decode(&content)
        .ok_or_else(|| refused("it does not parse"))?;
    let (_, certificate) =
        X509Certificate::from_der(der).map_err(|_| refused("its certificate does not parse"))?;
    if !certificate.validity().is_valid() {
        return Err(refused("its certificate is not valid now"));
    }
    let new_key = Sha256::digest(requested_key(&csr_der)?);
    let statement = fleet_protocol::bootstrap_proof::statement(&new_key);
    hivevm_pki::read::verify(certificate.public_key(), &statement, signature)
        .map_err(|_| refused("its signature does not verify with the certificate's key"))?;
    Ok(Some(der.to_vec()))
}

/// The certificate (DER) a CSR's bootstrap proof embeds, read without checking the proof.
/// `Ok(None)` for a request without a proof.
///
/// # Errors
/// Returns the `BadRequest` text for a request that is not one PEM block, a proof that does not
/// parse, or a request that carries a renewal proof beside it.
pub fn bootstrap_proof_certificate(csr_pem: &str) -> Result<Option<Vec<u8>>, String> {
    use base64::Engine as _;
    let csr_der = hivevm_pki::csr::der(csr_pem.as_bytes())
        .map_err(|e| crate::trust::error::with_causes(&e))?;
    let Some(encoded) = fleet_protocol::csr::proof(&csr_der, Proof::Bootstrap)
        .map_err(|e| crate::trust::error::with_causes(&e))?
    else {
        return Ok(None);
    };
    let unparsed = || "the bootstrap proof does not hold: it does not parse".to_string();
    let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| unparsed())?;
    let (der, _) = fleet_protocol::bootstrap_proof::decode(&content).ok_or_else(unparsed)?;
    X509Certificate::from_der(der).map_err(|_| unparsed())?;
    Ok(Some(der.to_vec()))
}

/// The issuer and serial of the certificate (DER) `der`, or `None` when it does not parse.
#[must_use]
pub fn cert_id(der: &[u8]) -> Option<CertId> {
    let (_, certificate) = X509Certificate::from_der(der).ok()?;
    let (issuer, serial) = hivevm_pki::read::id(&certificate);
    Some(CertId { issuer, serial })
}

/// What a certificate (DER) says about itself: issuer and serial, subject, the SHA-256 of its
/// public key, and when it expires — for the register, and for a peer's certificate at admission.
///
/// # Errors
/// Returns an error when the certificate does not parse or its serial is longer than 20 octets.
pub fn facts(der: &[u8]) -> Result<Facts, String> {
    use sha2::{Digest, Sha256};
    // A serial past RFC 5280's 20 octets is refused here: the register and every Gateway's list
    // are bounded on that length (Q-2).
    let cert =
        hivevm_pki::read::certificate(der).map_err(|e| crate::trust::error::with_causes(&e))?;
    let not_after = cert.validity().not_after.timestamp();
    let host = fleet_protocol::host::read::host(&cert);
    let (issuer, serial) = hivevm_pki::read::id(&cert);
    Ok(Facts {
        id: CertId { issuer, serial },
        issuer_name: name_text(cert.issuer()),
        subject: name_text(cert.subject()),
        // The key itself, not its SubjectPublicKeyInfo: the fingerprint an enrolment request is
        // listed by and the Client logs.
        key_fingerprint: hex::encode(Sha256::digest(&cert.public_key().subject_public_key.data)),
        not_after_ms: u64::try_from(not_after).unwrap_or(0).saturating_mul(1000),
        host,
        subject_values: subject_values(cert.subject()),
    })
}

/// A name as text, for the operator to read: `C=AT, O=…, organizationIdentifier=…, CN=…`. The
/// parser's own registry knows no `organizationIdentifier` and would print its OID.
pub(crate) fn name_text(name: &x509_parser::x509::X509Name<'_>) -> String {
    use x509_parser::oid_registry::{OidEntry, OidRegistry};
    static REGISTRY: std::sync::LazyLock<OidRegistry<'static>> = std::sync::LazyLock::new(|| {
        let mut registry = OidRegistry::default().with_all_crypto().with_x509();
        registry.insert(
            x509_parser::oid_registry::asn1_rs::oid!(2.5.4 .97),
            OidEntry::new("organizationIdentifier", "X.520 organizationIdentifier"),
        );
        registry
    });
    name.to_string_with_registry(&REGISTRY)
        .unwrap_or_else(|_| name.to_string())
}

/// The values of a subject a Host carries (SRV-fleet-record-agents-hosts §15), each the first of
/// its attribute. A value that is not a string is left out.
pub(crate) fn subject_values(name: &x509_parser::x509::X509Name<'_>) -> SubjectValues {
    let first = |oid: &str| {
        name.iter_attributes()
            .filter(|attribute| attribute.attr_type().to_id_string() == oid)
            .find_map(|attribute| attribute.as_str().ok())
            .unwrap_or_default()
            .to_string()
    };
    SubjectValues {
        country: first("2.5.4.6"),
        state: first("2.5.4.8"),
        locality: first("2.5.4.7"),
        organization: first("2.5.4.10"),
        organizational_unit: first("2.5.4.11"),
        organization_identifier: first("2.5.4.97"),
    }
}

/// The six values a bootstrap certificate's subject carries into a host certificate, read under
/// the rules they were issued by (SEC-enrolment-bootstrap-or-token §1 and
/// CLT-modes-and-gateway-bounds §23): each attribute at most once, a country of two upper-case
/// letters as a `PrintableString`, every other value of 1 to 64 characters without a control
/// character as a `UTF8String` or a `PrintableString`, and an organization and an organizational
/// unit present. Every other attribute, the common name included, is passed over. The certificate
/// may come from a foreign PKI, so nothing in it is taken on trust.
///
/// # Errors
/// Returns why the subject cannot be carried, naming the attribute.
pub(crate) fn carried_subject(
    name: &x509_parser::x509::X509Name<'_>,
) -> Result<SubjectValues, String> {
    use crate::trust::bootstrap::Attribute;
    use x509_parser::der_parser::asn1_rs::Tag;
    let mut values = SubjectValues::default();
    let mut seen = Vec::new();
    for entry in name.iter_attributes() {
        let oid = entry.attr_type().to_id_string();
        let Some(attribute) = Attribute::CARRIED
            .into_iter()
            .find(|attribute| attribute.oid() == oid)
        else {
            continue;
        };
        let key = attribute.key();
        if seen.contains(&attribute) {
            return Err(format!("{key} appears more than once"));
        }
        seen.push(attribute);
        // The country is a PrintableString. Every other value may be a UTF8String or the
        // PrintableString older PKIs write, a subset of it; it is carried as a UTF8String
        // (CLT-modes-and-gateway-bounds §23).
        let tag = entry.attr_value().tag();
        let (fits, encoding) = if attribute.printable() {
            (tag == Tag::PrintableString, "PrintableString")
        } else {
            (
                tag == Tag::Utf8String || tag == Tag::PrintableString,
                "UTF8String or PrintableString",
            )
        };
        if !fits {
            return Err(format!("{key} is not encoded as a {encoding}"));
        }
        let value = entry
            .as_str()
            .map_err(|_| format!("{key} is not a {encoding}"))?;
        attribute.check(value)?;
        attribute.set(&mut values, value.to_string());
    }
    // Every Host names a customer and a site its Selectors can rely on
    // (SEC-enrolment-bootstrap-or-token §1).
    for attribute in [Attribute::Organization, Attribute::OrganizationalUnit] {
        if attribute.of(&values).is_empty() {
            return Err(format!("{} is missing", attribute.key()));
        }
    }
    Ok(values)
}

/// A subject of `attributes` in their order, each in the encoding
/// SEC-enrolment-bootstrap-or-token §1 gives it.
///
/// # Errors
/// Returns an error for a country that a `PrintableString` cannot hold.
fn distinguished_name(
    attributes: &[(crate::trust::bootstrap::Attribute, String)],
) -> Result<rcgen::DistinguishedName, String> {
    use crate::trust::bootstrap::Attribute;
    let mut name = rcgen::DistinguishedName::new();
    for (attribute, value) in attributes {
        let kind = match attribute {
            Attribute::Country => rcgen::DnType::CountryName,
            Attribute::State => rcgen::DnType::StateOrProvinceName,
            Attribute::Locality => rcgen::DnType::LocalityName,
            Attribute::Organization => rcgen::DnType::OrganizationName,
            Attribute::OrganizationalUnit => rcgen::DnType::OrganizationalUnitName,
            Attribute::OrganizationIdentifier => rcgen::DnType::CustomDnType(vec![2, 5, 4, 97]),
            Attribute::CommonName => rcgen::DnType::CommonName,
        };
        let value = if attribute.printable() {
            rcgen::DnValue::PrintableString(
                rcgen::string::PrintableString::try_from(value.as_str())
                    .map_err(|_| format!("{} {value:?} is no PrintableString", attribute.key()))?,
            )
        } else {
            rcgen::DnValue::Utf8String(value.clone())
        };
        name.push(kind, value);
    }
    Ok(name)
}

/// Checks a CSR's claims to an `instance_uid` against its sender's
/// (SEC-admission-bootstrap-ca-optional): every canonical UUID in the subject or in a requested SAN
/// that carries text must be `sender`. `ml_dsa_65` is whether the build reads ML-DSA-65 requests,
/// as [`hivevm_tls::ml_dsa::available`] answers.
///
/// # Errors
/// Returns the `BadRequest` text for a request that does not parse or claims another identity.
pub fn check_claims(csr_pem: &str, sender: &[u8], ml_dsa_65: bool) -> Result<(), String> {
    let (der, request) = read_request(csr_pem, ml_dsa_65)?;
    let values = match request {
        Request::Classical(request) => claimed_values(&request),
        Request::MlDsa(_) => ml_dsa_claimed_values(&der)?,
    };
    for value in &values {
        for claim in uuid_claims(value) {
            if claim.as_slice() != sender {
                return Err(format!(
                    "the certificate signing request claims the instance_uid {}, which is not \
                     the sender's",
                    hivevm_opamp::uid::InstanceUid::from_wire(&claim)
                        .map_or_else(|| hex::encode(claim), |uid| uid.to_string())
                ));
            }
        }
    }
    Ok(())
}

/// The values of a classical request a claim is searched in: every value of its subject, and
/// every requested SAN that carries text but a proof.
fn claimed_values(request: &CertificateSigningRequestParams) -> Vec<String> {
    let mut values: Vec<String> = request
        .params
        .distinguished_name
        .iter()
        .map(|(_, value)| dn_text(value))
        .collect();
    for san in &request.params.subject_alt_names {
        match san {
            SanType::DnsName(name) => values.push(name.as_str().to_string()),
            // A renewal proof is base64 this project wrote, never a claim
            // (SEC-admission-bootstrap-ca-optional).
            SanType::URI(uri)
                if uri
                    .as_str()
                    .starts_with(fleet_protocol::renewal::URI_PREFIX) => {}
            // So is a bootstrap proof (CLT-modes-and-gateway-bounds).
            SanType::URI(uri)
                if uri
                    .as_str()
                    .starts_with(fleet_protocol::bootstrap_proof::URI_PREFIX) => {}
            SanType::URI(uri) => values.push(uri.as_str().to_string()),
            SanType::Rfc822Name(mail) => values.push(mail.as_str().to_string()),
            _ => {}
        }
    }
    values
}

/// The values of an ML-DSA request a claim is searched in, as [`claimed_values`] reads a
/// classical one: read with `x509-parser` once `read_request` has checked its signature.
fn ml_dsa_claimed_values(der: &[u8]) -> Result<Vec<String>, String> {
    use x509_parser::extensions::{GeneralName, ParsedExtension};
    let (_, request) = x509_parser::certification_request::X509CertificationRequest::from_der(der)
        .map_err(|_| "the certificate signing request does not parse".to_string())?;
    let info = &request.certification_request_info;
    let mut values: Vec<String> = info.subject.iter_attributes().map(attribute_text).collect();
    for extension in request.requested_extensions().into_iter().flatten() {
        let ParsedExtension::SubjectAlternativeName(san) = extension else {
            continue;
        };
        for name in &san.general_names {
            match name {
                GeneralName::DNSName(name) => values.push((*name).to_string()),
                GeneralName::URI(uri)
                    if uri.starts_with(fleet_protocol::renewal::URI_PREFIX)
                        || uri.starts_with(fleet_protocol::bootstrap_proof::URI_PREFIX) => {}
                GeneralName::URI(uri) => values.push((*uri).to_string()),
                GeneralName::RFC822Name(mail) => values.push((*mail).to_string()),
                _ => {}
            }
        }
    }
    Ok(values)
}

/// A subject attribute's value as text, whatever string type it is in, as [`dn_text`] reads a
/// classical request's (SEC-admission-bootstrap-ca-optional §23).
fn attribute_text(attribute: &x509_parser::x509::AttributeTypeAndValue<'_>) -> String {
    use x509_parser::der_parser::asn1_rs::Tag;
    let value = attribute.attr_value();
    let data: &[u8] = value.data;
    match value.tag() {
        Tag::BmpString => String::from_utf16_lossy(
            &data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect::<Vec<_>>(),
        ),
        Tag::UniversalString => data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|quad| {
                char::from_u32(u32::from_be_bytes(*quad)).unwrap_or(char::REPLACEMENT_CHARACTER)
            })
            .collect(),
        _ => String::from_utf8_lossy(data).into_owned(),
    }
}

/// Every canonical UUID text — 8-4-4-4-12 hex digits, either case — in `value`, standing alone or
/// inside a longer value, but not as part of a longer run of hex digits
/// (SEC-admission-bootstrap-ca-optional §22).
fn uuid_claims(value: &str) -> Vec<[u8; 16]> {
    const GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let bytes = value.as_bytes();
    let mut claims = Vec::new();
    let mut start = 0;
    while start + 36 <= bytes.len() {
        let bounded_before = start == 0 || !bytes[start - 1].is_ascii_hexdigit();
        let bounded_after = bytes.get(start + 36).is_none_or(|b| !b.is_ascii_hexdigit());
        let mut at = start;
        let mut shaped = bounded_before && bounded_after;
        for (index, len) in GROUPS.iter().enumerate() {
            if !shaped {
                break;
            }
            shaped = bytes[at..at + len].iter().all(u8::is_ascii_hexdigit);
            at += len;
            if index < 4 {
                shaped = shaped && bytes[at] == b'-';
                at += 1;
            }
        }
        if shaped {
            let hex: String = value[start..start + 36]
                .chars()
                .filter(|c| *c != '-')
                .collect();
            let mut uid = [0u8; 16];
            if hex::decode_to_slice(&hex, &mut uid).is_ok() {
                claims.push(uid);
            }
            start += 36;
        } else {
            start += 1;
        }
    }
    claims
}

/// A PEM certificate signing request, decoded once and strictly ([`hivevm_pki::csr::der`]): its
/// DER, and what rcgen reads from those bytes — the request's self-signature verified. Every proof,
/// claim, and signed key is read from one request this way, never through a second PEM reader.
///
/// An ML-DSA key is told by its algorithm only where `ml_dsa_65` says the build reads ML-DSA-65;
/// without it every request is rcgen's, and one for an ML-DSA key does not parse, as in a build
/// without the feature (SEC-post-quantum-hybrid §5).
///
/// # Errors
/// Returns the `BadRequest` text for a request that is not exactly one PEM block, does not parse,
/// or whose signature does not verify.
fn read_request(csr_pem: &str, ml_dsa_65: bool) -> Result<(Vec<u8>, Request), String> {
    let der = hivevm_pki::csr::der(csr_pem.as_bytes())
        .map_err(|e| crate::trust::error::with_causes(&e))?;
    // An ML-DSA key is told by its algorithm and read by `hivevm-pki`; every other request is
    // rcgen's, as before (SEC-post-quantum-hybrid §43).
    if ml_dsa_65 {
        if let Ok((_, request)) =
            x509_parser::certification_request::X509CertificationRequest::from_der(&der)
        {
            let algorithm = &request.certification_request_info.subject_pki.algorithm;
            if hivevm_pki::ml_dsa::is_ml_dsa_65(
                &algorithm.algorithm.to_id_string(),
                "the request's key",
            )
            .map_err(|e| crate::trust::error::with_causes(&e))?
            {
                let request = hivevm_pki::ml_dsa::request(&der)
                    .map_err(|e| crate::trust::error::with_causes(&e))?
                    .ok_or("the certificate signing request does not parse")?;
                return Ok((der, Request::MlDsa(request)));
            }
        }
    }
    let request = CertificateSigningRequestParams::from_der(&der.as_slice().into())
        .map_err(|e| format!("the certificate signing request does not parse: {e}"))?;
    Ok((der, Request::Classical(Box::new(request))))
}

/// What a request asks for, as the reader of its kind read it, its self-signature verified.
enum Request {
    Classical(Box<CertificateSigningRequestParams>),
    MlDsa(hivevm_pki::ml_dsa::Request),
}

/// A subject of `attributes` in their order, in the encodings [`distinguished_name`] gives a
/// classical one, for a certificate `hivevm-pki`'s ML-DSA client CA issues.
///
/// # Errors
/// Returns an error for a country that a `PrintableString` cannot hold.
fn ml_dsa_subject(
    attributes: &[(crate::trust::bootstrap::Attribute, String)],
) -> Result<hivevm_pki::ml_dsa::Subject, String> {
    let mut subject = hivevm_pki::ml_dsa::Subject::new();
    for (attribute, value) in attributes {
        if attribute.printable() {
            subject
                .push_printable(attribute.oid(), value)
                .map_err(|_| format!("{} {value:?} is no PrintableString", attribute.key()))?;
        } else {
            subject.push_utf8(attribute.oid(), value);
        }
    }
    Ok(subject)
}

/// The SubjectPublicKeyInfo (DER) a certificate signing request (DER) asks to be certified.
fn requested_key(csr_der: &[u8]) -> Result<Vec<u8>, String> {
    let (_, csr) = x509_parser::certification_request::X509CertificationRequest::from_der(csr_der)
        .map_err(|_| "the certificate signing request does not parse".to_string())?;
    Ok(csr.certification_request_info.subject_pki.raw.to_vec())
}

/// `now + validity_days`, in the time type rcgen speaks.
fn not_after(validity_days: u32) -> Result<time::OffsetDateTime, String> {
    let seconds = i64::from(validity_days) * 24 * 60 * 60;
    time::OffsetDateTime::now_utc()
        .checked_add(time::Duration::seconds(seconds))
        .ok_or_else(|| format!("validity_days = {validity_days} is out of range"))
}

/// What an enrolment request says about itself (SEC-enrolment-bootstrap-or-token §16): its subject
/// and the SHA-256 fingerprint of the public key it asks to be certified, by which the queue knows
/// a re-sent request.
///
/// # Errors
/// Returns an error when the request does not parse or its signature does not verify.
pub fn enrolment_request(
    csr_pem: &str,
    instance_uid: &[u8],
    ml_dsa_65: bool,
) -> Result<crate::trust::enrolment::Request, String> {
    use rcgen::PublicKeyData as _;
    use sha2::{Digest, Sha256};
    let (der, request) = read_request(csr_pem, ml_dsa_65)?;
    let request = match request {
        Request::Classical(request) => request,
        Request::MlDsa(_) => return ml_dsa_enrolment_request(&der, csr_pem, instance_uid),
    };
    let subject = match request
        .params
        .distinguished_name
        .get(&rcgen::DnType::CommonName)
    {
        Some(value) => format!("CN={}", dn_text(value)),
        None => String::new(),
    };
    Ok(crate::trust::enrolment::Request {
        csr_pem: csr_pem.to_string(),
        subject,
        key_fingerprint: hex::encode(Sha256::digest(request.public_key.der_bytes())),
        instance_uid: instance_uid.to_vec(),
    })
}

/// What an ML-DSA enrolment request says about itself, as [`enrolment_request`] reads a
/// classical one: its common name and the SHA-256 of its public key.
fn ml_dsa_enrolment_request(
    der: &[u8],
    csr_pem: &str,
    instance_uid: &[u8],
) -> Result<crate::trust::enrolment::Request, String> {
    use sha2::{Digest, Sha256};
    let (_, request) = x509_parser::certification_request::X509CertificationRequest::from_der(der)
        .map_err(|_| "the certificate signing request does not parse".to_string())?;
    let info = &request.certification_request_info;
    let subject = info
        .subject
        .iter_common_name()
        .next()
        .map(|name| format!("CN={}", attribute_text(name)))
        .unwrap_or_default();
    Ok(crate::trust::enrolment::Request {
        csr_pem: csr_pem.to_string(),
        subject,
        key_fingerprint: hex::encode(Sha256::digest(&info.subject_pki.subject_public_key.data)),
        instance_uid: instance_uid.to_vec(),
    })
}

/// A distinguished-name value as text, whatever string type the request chose.
fn dn_text(value: &rcgen::DnValue) -> String {
    match value {
        rcgen::DnValue::Utf8String(s) => s.clone(),
        rcgen::DnValue::PrintableString(s) => s.as_str().to_string(),
        rcgen::DnValue::Ia5String(s) => s.as_str().to_string(),
        rcgen::DnValue::TeletexString(s) => s.as_str().to_string(),
        // Read as text, so a claim in either is found as in any other
        // (SEC-admission-bootstrap-ca-optional §23).
        rcgen::DnValue::BmpString(s) => String::from_utf16_lossy(
            &s.as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect::<Vec<_>>(),
        ),
        rcgen::DnValue::UniversalString(s) => s
            .as_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|quad| {
                char::from_u32(u32::from_be_bytes(*quad)).unwrap_or(char::REPLACEMENT_CHARACTER)
            })
            .collect(),
        other => format!("{other:?}"),
    }
}

impl crate::trust::signing::CertificateSigner for ClientCa {
    fn sign(
        &self,
        csr_pem: &str,
        host: &str,
        subject: &SubjectValues,
        use_case: UseCase,
    ) -> Result<Signed, String> {
        ClientCa::sign(self, csr_pem, host, subject, use_case)
    }

    fn renewal_proof(&self, csr_pem: &str) -> Result<Option<Facts>, String> {
        ClientCa::renewal_proof(self, csr_pem)
    }

    fn bootstrap_proof_id(&self, csr_pem: &str) -> Result<Option<CertId>, String> {
        Ok(bootstrap_proof_certificate(csr_pem)?
            .as_deref()
            .and_then(cert_id))
    }

    fn check_claims(&self, csr_pem: &str, sender: &[u8]) -> Result<(), String> {
        check_claims(csr_pem, sender, self.ml_dsa_65)
    }

    fn requested_kind(&self, csr_pem: &str) -> Result<KeyKind, String> {
        ClientCa::requested_kind(self, csr_pem)
    }

    fn issuer_kind(&self, issuer: &str) -> Option<KeyKind> {
        ClientCa::issuer_kind(self, issuer)
    }
}

/// The bootstrap CA with its key, which signs the bootstrap certificates an operator asks for
/// (SEC-enrolment-bootstrap-or-token). Loaded once at startup from `[enrolment]`.
pub struct BootstrapCa {
    issuer: Issuer<'static, CaKey>,
    /// The common name every bootstrap certificate carries (OPS-operator-program-fleetctl §19).
    leaf_name: String,
    not_after_ms: u64,
    key_fingerprint: String,
}

impl BootstrapCa {
    /// Loads the CA from `[enrolment]`, or `None` without `bootstrap_ca_key_file`.
    ///
    /// # Errors
    /// Refuses a file that cannot be read, a key that is not PKCS#8, a key that does not belong
    /// to `bootstrap_ca_file`, a key that is the client CA's
    /// (SEC-admission-bootstrap-ca-optional §17), and a CA whose name gives its certificates a
    /// common name longer than 64 characters (OPS-operator-program-fleetctl §19).
    pub fn from_config(
        enrolment: &crate::trust::sections::EnrolmentConfig,
        client_ca: Option<&ClientCaConfig>,
    ) -> Result<Option<Self>, String> {
        Self::from_config_on(enrolment, client_ca, None)
    }

    /// [`from_config`](Self::from_config), with the keys named by their labels read from `token`.
    ///
    /// # Errors
    /// As [`from_config`](Self::from_config), and naming the key when the token holds no such key.
    pub fn from_config_on(
        enrolment: &crate::trust::sections::EnrolmentConfig,
        client_ca: Option<&ClientCaConfig>,
        token: Option<&std::sync::Arc<crate::trust::pkcs11::Token>>,
    ) -> Result<Option<Self>, String> {
        use rcgen::PublicKeyData as _;
        let named = match (
            &enrolment.bootstrap_ca_key_file,
            &enrolment.bootstrap_ca_key_label,
        ) {
            (Some(file), _) => format!("[enrolment] bootstrap_ca_key_file {}", file.display()),
            (None, Some(label)) => format!("[enrolment] bootstrap_ca_key_label {label:?}"),
            (None, None) => return Ok(None),
        };
        // The configuration's check refuses a key without its certificate first, naming the key
        // setting (SEC-admission-bootstrap-ca-optional §17).
        let Some(bootstrap_ca_file) = &enrolment.bootstrap_ca_file else {
            return Err(format!(
                "{named} is set without [enrolment] bootstrap_ca_file"
            ));
        };
        let der = first_certificate(bootstrap_ca_file)?;
        let key = CaKey::load(
            (
                "[enrolment] bootstrap_ca_key_file",
                enrolment.bootstrap_ca_key_file.as_deref(),
            ),
            (
                "[enrolment] bootstrap_ca_key_label",
                enrolment.bootstrap_ca_key_label.as_deref(),
            ),
            token,
        )?;
        let (_, cert) = X509Certificate::from_der(&der)
            .map_err(|e| format!("cannot read {}: {e}", bootstrap_ca_file.display()))?;
        if cert.public_key().raw != key.subject_public_key_info().as_slice() {
            return Err(format!(
                "{named} is not the key of bootstrap_ca_file {}",
                bootstrap_ca_file.display()
            ));
        }
        if let Some(client_ca) = client_ca {
            let client_key = CaKey::load(
                ("[client_ca] key_file", client_ca.key_file.as_deref()),
                ("[client_ca] key_label", client_ca.key_label.as_deref()),
                token,
            )?;
            if client_key.subject_public_key_info() == key.subject_public_key_info() {
                return Err(format!(
                    "{named} is the client CA's key — the bootstrap CA must be a CA of its own"
                ));
            }
        }
        let leaf_name = leaf_name(bootstrap_ca_file, &der)?;
        let key_fingerprint = {
            use sha2::{Digest, Sha256};
            hex::encode(Sha256::digest(&cert.public_key().subject_public_key.data))
        };
        let not_after_ms = u64::try_from(cert.validity().not_after.timestamp())
            .unwrap_or(0)
            .saturating_mul(1000);
        let issuer = authority(bootstrap_ca_file, &der, key)?;
        Ok(Some(BootstrapCa {
            issuer,
            leaf_name,
            not_after_ms,
            key_fingerprint,
        }))
    }
}

impl crate::trust::bootstrap::BootstrapSigner for BootstrapCa {
    fn leaf_common_name(&self) -> String {
        self.leaf_name.clone()
    }

    fn ca_not_after_ms(&self) -> u64 {
        self.not_after_ms
    }

    fn ca_key_fingerprint(&self) -> String {
        self.key_fingerprint.clone()
    }

    fn sign(
        &self,
        subject: &[(crate::trust::bootstrap::Attribute, String)],
        now_ms: u64,
        not_after_ms: u64,
        password: &str,
    ) -> Result<crate::trust::bootstrap::Pair, String> {
        use crate::trust::bootstrap::Pair;
        // P-256 by name (SEC-enrolment-bootstrap-or-token §3): rcgen's default is P-384 since
        // 0.14.11.
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256)
            .map_err(|e| format!("cannot make a key: {e}"))?;
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = distinguished_name(subject)?;
        // A client-authentication leaf and nothing more (SEC-enrolment-bootstrap-or-token §3).
        issue::leaf(&mut params, Role::Client).map_err(|e| crate::trust::error::with_causes(&e))?;
        params.not_before = at_ms(now_ms)? - CLOCK_SKEW;
        params.not_after = at_ms(not_after_ms)?;
        let permit = self.issuer.key().reserve()?;
        let certificate = params
            .signed_by(&key, &self.issuer)
            .map_err(|e| format!("cannot sign the bootstrap certificate: {e}"))?;
        let facts = facts(certificate.der());
        self.issuer.key().audit(
            permit,
            facts.as_ref().ok().map(|facts| &facts.id),
            UseCase::BootstrapIssue,
        );
        let facts = facts?;
        let (_, parsed) = X509Certificate::from_der(certificate.der())
            .map_err(|e| format!("the bootstrap certificate does not parse: {e}"))?;
        // The key leaves only sealed with its certificate (SEC-enrolment-bootstrap-or-token §3);
        // its DER is wiped once it is sealed (SEC-client-secrets-kept-close).
        let key_der = Zeroizing::new(key.serialize_der());
        let pkcs12 = fleet_protocol::pkcs12::file::seal(certificate.der(), &key_der, password)
            .map_err(|e| crate::trust::error::with_causes(&e))?;
        Ok(Pair {
            serial: facts.id.serial.clone(),
            id: facts.id,
            subject: facts.subject,
            key_fingerprint: facts.key_fingerprint,
            not_before_ms: u64::try_from(parsed.validity().not_before.timestamp())
                .unwrap_or(0)
                .saturating_mul(1000),
            not_after_ms: facts.not_after_ms,
            certificate_pem: certificate.pem(),
            pkcs12,
        })
    }
}

/// A CA's private key: a PKCS#8 file read at startup, or a key on the `[pkcs11]` token named by its
/// label, which signs there
/// (SEC-admission-bootstrap-ca-optional §37).
pub enum CaKey {
    File(Box<KeyPair>),
    Token(crate::trust::pkcs11::TokenKey),
}

/// The private key in `key_file`, PKCS#8 PEM. The text is wiped when it is dropped; what `rcgen`
/// and `ring` keep of it is theirs (SEC-client-secrets-kept-close).
///
/// # Errors
/// Fails naming `key_file` when it cannot be read or holds no key `rcgen` reads.
fn read_key(key_file: &std::path::Path) -> Result<KeyPair, String> {
    let key_pem = std::fs::read_to_string(key_file)
        .map(Zeroizing::new)
        .map_err(|e| format!("cannot read {}: {e}", key_file.display()))?;
    KeyPair::from_pem(&key_pem).map_err(|e| format!("cannot read {}: {e}", key_file.display()))
}

/// The authority that signs with `key` under the CA certificate `cert_der`, the first certificate
/// of `cert_file`.
///
/// # Errors
/// Fails naming `cert_file` when the certificate cannot serve as a CA.
fn authority<K: rcgen::SigningKey>(
    cert_file: &std::path::Path,
    cert_der: &[u8],
    key: K,
) -> Result<Issuer<'static, K>, String> {
    issue::authority(cert_der, key).map_err(|e| match e {
        hivevm_pki::Error::NotACa(e) => {
            format!("cannot use {} as a CA: {e}", cert_file.display())
        }
        other => crate::trust::error::with_causes(&other),
    })
}

impl CaKey {
    /// The key one of two settings names: `file`'s key file, or `label`'s key on `token`.
    ///
    /// # Errors
    /// Fails naming the setting when the file does not read as PKCS#8, when no token is open for
    /// a label, or when the token holds no such key.
    pub fn load(
        (file_key, file): (&str, Option<&std::path::Path>),
        (label_key, label): (&str, Option<&str>),
        token: Option<&std::sync::Arc<crate::trust::pkcs11::Token>>,
    ) -> Result<Self, String> {
        match (file, label) {
            (Some(file), _) => read_key(file).map(|key| CaKey::File(Box::new(key))),
            (None, Some(label)) => token
                .ok_or_else(|| {
                    format!("{label_key} {label:?} names a key on a token, and [pkcs11] is not set")
                })?
                .key(label_key, label)
                .map(CaKey::Token),
            (None, None) => Err(format!("neither {file_key} nor {label_key} is set")),
        }
    }

    /// The label of a key on the token.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        match self {
            CaKey::File(_) => None,
            CaKey::Token(key) => Some(key.label()),
        }
    }

    /// The place in the record a token key's signature is written to, held before it signs; a
    /// key file holds none.
    ///
    /// # Errors
    /// Returns an error when the record has no place for it: nothing is signed then.
    pub fn reserve(&self) -> Result<Option<crate::domain::audit::Permit>, String> {
        match self {
            CaKey::File(_) => Ok(None),
            CaKey::Token(key) => key.token().reserve().map(Some),
        }
    }

    /// Writes the entry of the certificate `id` a token key signed for `use_case` into `permit`;
    /// without `id`, when the signed certificate does not read, the entry names the key and the
    /// use case alone.
    pub fn audit(
        &self,
        permit: Option<crate::domain::audit::Permit>,
        id: Option<&CertId>,
        use_case: UseCase,
    ) {
        if let (Some(permit), CaKey::Token(key)) = (permit, self) {
            permit.write(crate::trust::pkcs11::signed_entry(
                key.label(),
                id,
                use_case,
            ));
        }
    }
}

impl rcgen::PublicKeyData for CaKey {
    fn der_bytes(&self) -> &[u8] {
        match self {
            CaKey::File(key) => key.der_bytes(),
            CaKey::Token(key) => key.der_bytes(),
        }
    }

    fn algorithm(&self) -> &'static rcgen::SignatureAlgorithm {
        match self {
            CaKey::File(key) => key.algorithm(),
            CaKey::Token(key) => key.algorithm(),
        }
    }
}

impl rcgen::SigningKey for CaKey {
    fn sign(&self, msg: &[u8]) -> Result<Vec<u8>, rcgen::Error> {
        match self {
            CaKey::File(key) => key.sign(msg),
            CaKey::Token(key) => key.sign(msg),
        }
    }
}

/// The common name a CA's certificates carry (OPS-operator-program-fleetctl §19), from the CA's own
/// common name, or its whole subject when it has none.
///
/// # Errors
/// Refuses a CA that does not parse, and one whose derived name exceeds 64 characters.
fn leaf_name(path: &std::path::Path, ca_der: &[u8]) -> Result<String, String> {
    use fleet_protocol::naming;
    let (_, cert) = X509Certificate::from_der(ca_der)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let ca_name = cert
        .subject()
        .iter_common_name()
        .next()
        .and_then(|cn| cn.as_str().ok())
        .map_or_else(|| cert.subject().to_string(), str::to_string);
    let name = naming::leaf_common_name(&ca_name);
    if name.chars().count() > naming::MAX_COMMON_NAME {
        return Err(format!(
            "{}: the certificates of a CA named {ca_name:?} would be named {name:?}, longer than \
             {} characters",
            path.display(),
            naming::MAX_COMMON_NAME
        ));
    }
    Ok(name)
}

/// The first certificate of the CA file at `path`, DER, by the reader the operator tool uses.
fn first_certificate(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let pem = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    hivevm_tls::first_certificate(&pem)
        .map(|der| der.as_ref().to_vec())
        .map_err(|e| crate::trust::error::with_causes(&e))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// Milliseconds since the epoch, in the time type rcgen speaks.
fn at_ms(ms: u64) -> Result<time::OffsetDateTime, String> {
    time::OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000)
        .map_err(|e| format!("{ms} ms is out of range: {e}"))
}

/// Whether `certificate` is an end-entity certificate for client authentication, as webpki checks
/// one: no CA, and an extended key usage that, where present, includes clientAuth.
#[must_use]
pub fn is_client_auth_leaf(certificate: &X509Certificate<'_>) -> bool {
    let leaf = certificate
        .basic_constraints()
        .is_ok_and(|constraints| !constraints.is_some_and(|c| c.value.ca));
    let client_auth = certificate
        .extended_key_usage()
        .is_ok_and(|usage| usage.is_none_or(|usage| usage.value.client_auth));
    leaf && client_auth
}

#[cfg(test)]
#[path = "../../tests/source/mod.rs"]
mod source;

#[cfg(test)]
mod tests {
    /// A CA whose certificates would be named at the bound of a common name is taken, and one past
    /// it refused in the words of today (OPS-operator-program-fleetctl §19).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_leaf_name_at_its_bound_is_taken_and_one_past_it_refused() {
        let ca = |name: &str| {
            let key = rcgen::KeyPair::generate().expect("key");
            let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, name);
            params.self_signed(&key).expect("ca").der().to_vec()
        };
        let path = std::path::Path::new("client-ca.pem");
        let at = format!("{} CA", "x".repeat(52));
        assert_eq!(
            super::leaf_name(path, &ca(&at)).expect("64 characters"),
            format!("{} Certificate", "x".repeat(52))
        );
        let past = format!("{} CA", "x".repeat(53));
        assert_eq!(
            super::leaf_name(path, &ca(&past)).expect_err("65 characters"),
            format!(
                "client-ca.pem: the certificates of a CA named {past:?} would be named {:?}, \
                 longer than 64 characters",
                format!("{} Certificate", "x".repeat(53))
            )
        );
    }

    /// The DER of the PEM certificate `pem`.
    fn example_der(pem: &str) -> Vec<u8> {
        hivevm_tls::certificates(pem.as_bytes()).expect("one certificate")[0].to_vec()
    }

    /// Each fixed request of `fleet-protocol` is read as the Server reads it: the bootstrap
    /// request's proof names the bootstrap certificate and holds, and each renewal request's
    /// proof, the ML-DSA-65 one among them, names a certificate of the example's host and its
    /// signature holds over the request's key, read as `renewal_proof` reads it, short of the CA's
    /// checks, which need a key the example does not keep; the certificate that names no host is
    /// taken for the example's derived host (DEV-client-server-own-repositories §16).
    /// Verifies: DEV-client-server-own-repositories, CLT-modes-and-gateway-bounds
    #[test]
    fn the_fixed_requests_are_read_as_their_proofs() {
        use base64::Engine as _;
        use sha2::{Digest as _, Sha256};
        let host = include_str!("../../../fleet-protocol/examples/host.txt");
        let hostless = example_der(include_str!(
            "../../../fleet-protocol/examples/hostless-certificate.pem"
        ));
        let bootstrap = include_str!("../../../fleet-protocol/examples/bootstrap-request.pem");
        assert_eq!(bootstrap_proof(bootstrap), Ok(Some(hostless.clone())));
        assert_eq!(
            bootstrap_proof_certificate(bootstrap),
            Ok(Some(hostless.clone()))
        );
        let id = cert_id(&hostless).expect("parses");
        assert_eq!(
            fleet_protocol::host::derived(&id.issuer, &id.serial),
            include_str!("../../../fleet-protocol/examples/derived-host.txt")
        );
        assert_eq!(facts(&hostless).expect("facts").host, None);

        for (request, ml_dsa_65) in [
            (
                include_str!("../../../fleet-protocol/examples/renewal-request.pem"),
                false,
            ),
            (
                include_str!("../../../fleet-protocol/examples/ml-dsa-renewal-request.pem"),
                true,
            ),
        ] {
            let (csr_der, _) = read_request(request, ml_dsa_65).expect("the request reads");
            let encoded = fleet_protocol::csr::proof(&csr_der, Proof::Renewal)
                .expect("one proof")
                .expect("a renewal proof");
            assert!(matches!(
                fleet_protocol::csr::proof(&csr_der, Proof::Bootstrap),
                Ok(None)
            ));
            let content = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(encoded)
                .expect("base64url");
            let (old_der, signature) = fleet_protocol::renewal::decode(&content).expect("parses");
            let old = hivevm_pki::read::certificate(old_der).expect("a certificate");
            let statement = fleet_protocol::renewal::statement(&Sha256::digest(
                requested_key(&csr_der).expect("its key"),
            ));
            hivevm_pki::read::verify(old.public_key(), &statement, signature).expect("holds");
            assert_eq!(facts(old_der).expect("facts").host.as_deref(), Some(host));
        }
        let named = example_der(include_str!(
            "../../../fleet-protocol/examples/host-certificate.pem"
        ));
        assert_eq!(facts(&named).expect("facts").host.as_deref(), Some(host));
    }

    use super::*;
    use rcgen::{ExtendedKeyUsagePurpose, KeyUsagePurpose};

    /// A CA key file that cannot be read or holds no key, and a certificate that cannot serve as
    /// a CA, are refused naming their file: the Server reads the key itself and hands it to
    /// `hivevm-pki`, whose errors name no file.
    /// Verifies: OPS-operator-program-fleetctl, DEV-client-server-own-repositories
    #[test]
    fn a_ca_key_file_and_a_non_ca_certificate_are_named_when_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("none-key.pem");
        let error = read_key(&missing).expect_err("refused");
        assert!(
            error.starts_with("cannot read ") && error.contains("none-key.pem"),
            "{error}"
        );
        let not_a_key = dir.path().join("not-a-key.pem");
        std::fs::write(&not_a_key, "not a key").expect("write");
        let error = read_key(&not_a_key).expect_err("not a key");
        assert!(error.contains("not-a-key.pem"), "{error}");
        let key = KeyPair::generate().expect("key");
        let error =
            authority(&dir.path().join("ca.pem"), b"not a certificate", key).expect_err("no CA");
        assert!(
            error.starts_with("cannot use ") && error.contains("ca.pem as a CA: "),
            "{error}"
        );
    }

    /// A CA and a Client, end to end: the Client's key never leaves it, and what comes back is a
    /// certificate the CA signed over the public half it was sent.
    fn ca() -> (String, String) {
        let key = KeyPair::generate().expect("ca key");
        let mut params =
            rcgen::CertificateParams::new(vec!["opamp-fleet-ca".to_string()]).expect("ca params");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("self-signed ca");
        (cert.pem(), key.serialize_pem())
    }

    /// A renewal proof's certificate from another CA of `client_ca_file` holds only as the
    /// handshake would admit it: a client-authentication leaf issued directly by that CA. A
    /// serverAuth-only leaf and a CA certificate it issued are refused; a client leaf of it holds.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_proof_from_another_ca_holds_only_for_a_client_leaf_it_issued() {
        let other_key = KeyPair::generate().expect("other CA key");
        let mut params = rcgen::CertificateParams::default();
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "operator PKI");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let other_pem = params.self_signed(&other_key).expect("other CA").pem();
        let other = Issuer::from_ca_cert_pem(
            &other_pem,
            KeyPair::from_pem(&other_key.serialize_pem()).expect("key"),
        )
        .expect("issuer");
        let issue = |shape: &dyn Fn(&mut rcgen::CertificateParams)| {
            let key = KeyPair::generate().expect("key");
            let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
            params.subject_alt_names.push(SanType::URI(
                format!("{HOST_URI_PREFIX}someone-else")
                    .try_into()
                    .expect("uri"),
            ));
            shape(&mut params);
            let cert = params.signed_by(&key, &other).expect("signed");
            (cert.pem(), key)
        };
        let ca = client_ca(90).trusting(vec![cert_der(&other_pem)]);

        let (server_only, key) = issue(&|params| {
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        });
        let err = ca
            .renewal_proof(&renewing(&server_only, &key))
            .expect_err("a serverAuth-only leaf");
        assert!(err.contains("no client-authentication leaf"), "{err}");

        let (intermediate, key) = issue(&|params| {
            params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        });
        let err = ca
            .renewal_proof(&renewing(&intermediate, &key))
            .expect_err("a CA certificate");
        assert!(err.contains("no client-authentication leaf"), "{err}");

        let (client, key) = issue(&|params| {
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ClientAuth];
        });
        let proven = ca
            .renewal_proof(&renewing(&client, &key))
            .expect("a client leaf of the other CA")
            .expect("a proof");
        assert_eq!(proven.host.as_deref(), Some("someone-else"));
        assert!(
            client_ca(90)
                .renewal_proof(&renewing(&client, &key))
                .is_err(),
            "without the other CA beside it, the proof is not this CA's"
        );
    }

    /// A certificate whose serial is longer than RFC 5280's 20 octets is not taken; one of 20 is.
    /// Verifies: Q-2
    #[test]
    fn a_certificate_with_a_serial_past_twenty_octets_is_not_taken() {
        let with_serial = |octets: usize| {
            let key = KeyPair::generate().expect("key");
            let mut params =
                rcgen::CertificateParams::new(vec!["edge".to_string()]).expect("params");
            let mut serial = vec![0x11; octets];
            serial[0] = 0x01;
            params.serial_number = Some(rcgen::SerialNumber::from(serial));
            params.self_signed(&key).expect("cert").der().to_vec()
        };
        assert!(facts(&with_serial(20)).is_ok());
        let refused = facts(&with_serial(21)).expect_err("21 octets");
        assert!(refused.contains("20 octets"), "{refused}");
    }

    fn csr(common_name: &str) -> String {
        let key = KeyPair::generate().expect("client key");
        let params =
            rcgen::CertificateParams::new(vec![common_name.to_string()]).expect("client params");
        params
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("csr pem")
    }

    fn client_ca(validity_days: u32) -> ClientCa {
        let (cert_pem, key_pem) = ca();
        let key = KeyPair::from_pem(&key_pem).expect("ca key");
        let ca_der = hivevm_tls::certificates(cert_pem.as_bytes()).expect("ca")[0]
            .as_ref()
            .to_vec();
        ClientCa {
            issuer: Issuer::from_ca_cert_pem(&cert_pem, CaKey::File(Box::new(key)))
                .expect("issuer"),
            trusted: Vec::new(),
            validity_days,
            validity: None,
            leaf_name: leaf_name(std::path::Path::new("client-ca.pem"), &ca_der).expect("name"),
            ca_der,
            ml_dsa: None,
            ml_dsa_65: true,
            kinds: Vec::new(),
        }
    }

    /// The values a Host carries are read from a certificate's subject, each by its attribute,
    /// `organizationIdentifier` included; one the subject lacks stays empty.
    /// Verifies: SRV-fleet-record-agents-hosts
    #[test]
    fn a_certificates_subject_values_are_read_by_attribute() {
        let key = KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::default();
        let name = &mut params.distinguished_name;
        name.push(rcgen::DnType::CountryName, "AT");
        name.push(rcgen::DnType::StateOrProvinceName, "Wien");
        name.push(rcgen::DnType::OrganizationName, "Kunde GmbH");
        name.push(rcgen::DnType::OrganizationalUnitName, "Werk Nord");
        name.push(
            rcgen::DnType::CustomDnType(vec![2, 5, 4, 97]),
            "VATAT-U12345678",
        );
        name.push(rcgen::DnType::CommonName, "edge-01");
        let cert = params.self_signed(&key).expect("certificate");
        let values = facts(cert.der()).expect("facts").subject_values;
        assert_eq!(
            values,
            SubjectValues {
                country: "AT".into(),
                state: "Wien".into(),
                locality: String::new(),
                organization: "Kunde GmbH".into(),
                organizational_unit: "Werk Nord".into(),
                organization_identifier: "VATAT-U12345678".into(),
            }
        );
        assert_eq!(
            values.attributes().collect::<Vec<_>>(),
            [
                ("fleet.host.country", "AT"),
                ("fleet.host.state", "Wien"),
                ("fleet.host.organization", "Kunde GmbH"),
                ("fleet.host.site", "Werk Nord"),
                ("fleet.host.organization_id", "VATAT-U12345678"),
            ]
        );
    }

    /// A CA named `common_name`, as PEM certificate and key.
    fn named_ca(common_name: &str) -> (String, String) {
        let key = KeyPair::generate().expect("ca key");
        let mut params = rcgen::CertificateParams::default();
        params
            .distinguished_name
            .push(rcgen::DnType::OrganizationName, "Acme AG");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, common_name);
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
        let cert = params.self_signed(&key).expect("self-signed ca");
        (cert.pem(), key.serialize_pem())
    }

    fn client_ca_config(dir: &std::path::Path, cert_pem: &str, key_pem: &str) -> ClientCaConfig {
        std::fs::write(dir.join("client-ca.pem"), cert_pem).expect("write");
        std::fs::write(dir.join("client-ca-key.pem"), key_pem).expect("write");
        ClientCaConfig {
            cert_file_ml_dsa: None,
            key_file_ml_dsa: None,
            cert_file: dir.join("client-ca.pem"),
            key_file: Some(dir.join("client-ca-key.pem")),
            key_label: None,
            validity_days: 30,
        }
    }

    /// A host certificate's subject is the Server's: the common name derived from the client CA's
    /// and nothing of the request's (SEC-enrolment-bootstrap-or-token §17 and
    /// OPS-operator-program-fleetctl §19).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_host_certificate_is_named_by_its_ca_not_by_its_request() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca("Acme Fleet Client CA");
        let ca = ClientCa::from_config(&client_ca_config(dir.path(), &cert_pem, &key_pem), true)
            .expect("loads");
        let issued = ca
            .sign(
                &hostile_csr(),
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("issued")
            .pem;
        let der = hivevm_tls::certificates(issued.as_bytes()).expect("pem");
        let (_, cert) = X509Certificate::from_der(der[0].as_ref()).expect("parse");
        assert_eq!(
            cert.subject().to_string(),
            "CN=Acme Fleet Client Certificate"
        );
    }

    /// A CA whose certificates' name would exceed 64 characters stops the Server at startup
    /// (OPS-operator-program-fleetctl §19).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_ca_whose_certificates_name_is_too_long_is_refused() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca(&format!("{} CA", "x".repeat(53)));
        let Err(err) =
            ClientCa::from_config(&client_ca_config(dir.path(), &cert_pem, &key_pem), true)
        else {
            panic!("a client CA whose certificates' name is 65 characters was accepted");
        };
        assert!(err.contains("longer than 64"), "{err}");
        let Err(err) =
            BootstrapCa::from_config(&enrolment_with(dir.path(), &cert_pem, &key_pem), None)
        else {
            panic!("a bootstrap CA whose certificates' name is 65 characters was accepted");
        };
        assert!(err.contains("longer than 64"), "{err}");
        let (cert_pem, key_pem) = named_ca(&format!("{} CA", "x".repeat(52)));
        assert!(
            ClientCa::from_config(&client_ca_config(dir.path(), &cert_pem, &key_pem), true).is_ok()
        );
    }

    /// The bootstrap CA names its certificates as the client CA does
    /// (OPS-operator-program-fleetctl §19).
    /// Verifies: OPS-operator-program-fleetctl
    #[test]
    fn a_bootstrap_certificate_is_named_by_its_ca() {
        use crate::trust::bootstrap::BootstrapSigner as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca("Acme Fleet Bootstrap CA");
        let signer =
            BootstrapCa::from_config(&enrolment_with(dir.path(), &cert_pem, &key_pem), None)
                .expect("loads")
                .expect("a key");
        assert_eq!(
            signer.leaf_common_name(),
            "Acme Fleet Bootstrap Certificate"
        );
    }

    /// A request that asks for the powers of a CA — `basicConstraints: CA`, a name of its own, and
    /// a wider extended key usage.
    fn hostile_csr() -> String {
        let key = KeyPair::generate().expect("client key");
        let mut params =
            rcgen::CertificateParams::new(vec!["edge-01".to_string()]).expect("client params");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.subject_alt_names.push(rcgen::SanType::DnsName(
            "evil.example".try_into().expect("san"),
        ));
        params
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("csr pem")
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn signs_a_request_into_a_certificate() {
        let issued = client_ca(90)
            .sign(
                &csr("edge-01"),
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("issued")
            .pem;
        assert!(issued.starts_with("-----BEGIN CERTIFICATE-----"));
        // What came back is a certificate, not the request echoed back.
        assert!(!issued.contains("CERTIFICATE REQUEST"));
    }

    /// A CSR asking for CA powers is signed into a plain client-auth leaf: the request does not get
    /// to choose the certificate's powers (a CA cert chaining to the fleet CA could mint more). The
    /// issued certificate must be non-CA, carry only `clientAuth`, and none of the CSR's SANs —
    /// only its host.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn the_request_cannot_dictate_the_certificates_powers() {
        let issued = client_ca(90)
            .sign(
                &hostile_csr(),
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("issued")
            .pem;
        let der = cert_der(&issued);
        let (_, cert) = X509Certificate::from_der(&der).expect("der");

        // Absent basic constraints means non-CA, which is fine; present, it must say non-CA.
        if let Some(bc) = cert
            .basic_constraints()
            .expect("basic constraints readable")
        {
            assert!(!bc.value.ca, "the issued certificate must not be a CA");
        }
        let eku = cert
            .extended_key_usage()
            .expect("eku readable")
            .expect("eku present")
            .value;
        assert!(eku.client_auth, "the leaf authenticates a client");
        assert!(!eku.server_auth, "the CSR's serverAuth request was dropped");
        assert!(!eku.any, "no anyExtendedKeyUsage");
        let names: Vec<String> = cert
            .subject_alternative_name()
            .expect("san readable")
            .expect("the host")
            .value
            .general_names
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(
            names,
            vec![format!("URI({HOST_URI_PREFIX}host-1)")],
            "the CSR's SAN was dropped"
        );
    }

    /// An issued certificate's life is `validity_days` from now — not from a date long past, which
    /// would put it into its renewal window the moment it is issued and loop the Client into
    /// asking again and again.
    #[test]
    fn an_issued_certificate_lives_validity_days_from_now() {
        let issued = client_ca(90)
            .sign(
                &csr("edge-01"),
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("issued")
            .pem;
        let der = cert_der(&issued);
        let (_, cert) = X509Certificate::from_der(&der).expect("der");
        let now = time::OffsetDateTime::now_utc();
        let not_before = cert.validity().not_before.to_datetime();
        let not_after = cert.validity().not_after.to_datetime();
        assert!(
            now - not_before <= time::Duration::minutes(6),
            "{not_before}"
        );
        assert!(not_before <= now, "valid from the moment it is issued");
        let life = not_after - not_before;
        assert!(
            life >= time::Duration::days(90)
                && life <= time::Duration::days(90) + time::Duration::minutes(6)
        );
    }

    /// The Baseline makes this a MUST on the Server: a request it cannot act on is answered with a
    /// `BadRequest` error response, which is what the caller does with this `Err`.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn refuses_a_request_that_does_not_parse() {
        let error = client_ca(90)
            .sign(
                "-----BEGIN CERTIFICATE REQUEST-----\nnot base64\n-----END CERTIFICATE REQUEST-----",
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect_err("refused");
        assert!(error.contains("does not parse"), "{error}");
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn two_certificates_from_one_key_have_two_serials() {
        let ca = client_ca(90);
        let request = csr("edge-01");
        let first = ca
            .sign(
                &request,
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("first");
        let second = ca
            .sign(
                &request,
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("second");
        assert_ne!(first.facts.id.serial, second.facts.id.serial);
        assert_eq!(first.facts.key_fingerprint, second.facts.key_fingerprint);
        assert_eq!(first.facts.id.issuer, second.facts.id.issuer);
        assert!(
            first.facts.issuer_name.starts_with("CN="),
            "{}",
            first.facts.issuer_name
        );
    }

    /// The register knows a certificate's key by the fingerprint its request was listed and
    /// approved by, which is also the one the Client logs: one key, one fingerprint.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_certificate_carries_the_key_fingerprint_of_its_request() {
        let request = csr("edge-01");
        let signed = client_ca(90)
            .sign(
                &request,
                "host-1",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("signed");
        let enrolling = enrolment_request(&request, &[], true).expect("request");
        assert_eq!(signed.facts.key_fingerprint, enrolling.key_fingerprint);
    }

    const UID: &str = "0192a3b4-c5d6-7e8f-9a0b-1c2d3e4f5a6b";

    fn uid_bytes() -> Vec<u8> {
        hex::decode(UID.replace('-', "")).expect("hex")
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_canonical_uuid_anywhere_in_a_value_is_a_claim() {
        let upper = UID.to_uppercase();
        for value in [
            UID.to_string(),
            format!("agent {UID}"),
            format!("urn:uuid:{upper}"),
        ] {
            assert_eq!(
                uuid_claims(&value),
                vec![<[u8; 16]>::try_from(uid_bytes()).expect("16")]
            );
        }
        assert!(
            uuid_claims(&format!("a{UID}")).is_empty(),
            "a longer run of hex digits is no claim"
        );
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn hex_without_hyphens_is_no_claim() {
        assert!(uuid_claims(&UID.replace('-', "")).is_empty());
        assert!(uuid_claims("edge-01.example").is_empty());
    }

    fn csr_with(common_name: &str, sans: Vec<SanType>) -> String {
        let key = KeyPair::generate().expect("client key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, common_name);
        params.subject_alt_names = sans;
        params
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("csr pem")
    }

    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_san_is_read_for_claims() {
        let other = "0192a3b4-c5d6-7e8f-9a0b-000000000000";
        let request = csr_with(
            "edge-01",
            vec![SanType::URI(
                format!("urn:uuid:{other}").try_into().expect("uri"),
            )],
        );
        let error = check_claims(&request, &uid_bytes(), true).expect_err("another identity");
        assert!(error.contains(other), "{error}");
        assert!(check_claims(&csr_with(UID, Vec::new()), &uid_bytes(), true).is_ok());
        assert!(check_claims(&csr_with("edge-01", Vec::new()), &uid_bytes(), true).is_ok());
    }

    /// A claim in a subject attribute of another string type is read as any other.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_claim_in_a_bmp_or_universal_string_is_read() {
        let other = "0192a3b4-c5d6-7e8f-9a0b-000000000000";
        for value in [
            rcgen::DnValue::BmpString(other.try_into().expect("bmp")),
            rcgen::DnValue::UniversalString(other.try_into().expect("universal")),
        ] {
            let key = KeyPair::generate().expect("client key");
            let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
            params
                .distinguished_name
                .push(rcgen::DnType::CommonName, value);
            let request = params
                .serialize_request(&key)
                .expect("csr")
                .pem()
                .expect("pem");
            let error = check_claims(&request, &uid_bytes(), true).expect_err("a hidden claim");
            assert!(error.contains(other), "{error}");
        }
    }

    /// A CSR made with the key of a certificate this CA issued
    /// proves which certificate it renews.
    fn renewing(old_cert_pem: &str, old_key: &KeyPair) -> String {
        renewing_beside(old_cert_pem, old_key, &[])
    }

    /// [`renewing`], its SANs asking for `uris` after the proof.
    fn renewing_beside(old_cert_pem: &str, old_key: &KeyPair, uris: &[String]) -> String {
        use base64::Engine as _;
        use rcgen::{PublicKeyData as _, SigningKey as _};
        use sha2::{Digest, Sha256};
        let new_key = KeyPair::generate().expect("new key");
        let old_der = cert_der(old_cert_pem);
        let signature = old_key
            .sign(&fleet_protocol::renewal::statement(&Sha256::digest(
                new_key.subject_public_key_info(),
            )))
            .expect("sign");
        let proof = format!(
            "{}{}",
            fleet_protocol::renewal::URI_PREFIX,
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .encode(fleet_protocol::renewal::encode(&old_der, &signature))
        );
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        for uri in std::iter::once(&proof).chain(uris) {
            params
                .subject_alt_names
                .push(SanType::URI(uri.clone().try_into().expect("uri")));
        }
        params
            .serialize_request(&new_key)
            .expect("csr")
            .pem()
            .expect("pem")
    }

    /// A PEM block of a request whose bytes are no request is refused by the reader of a proof
    /// with the words `hivevm-pki` gives it, and its causes, as before the proof's error became
    /// the contract's own.
    /// Verifies: CLT-modes-and-gateway-bounds, DEV-client-server-own-repositories
    #[test]
    fn a_request_that_does_not_parse_is_refused_with_the_libraries_words() {
        use base64::Engine as _;
        let pem = format!(
            "-----BEGIN CERTIFICATE REQUEST-----\n{}\n-----END CERTIFICATE REQUEST-----\n",
            base64::engine::general_purpose::STANDARD.encode(b"no request at all")
        );
        let expected = crate::trust::error::with_causes(&hivevm_pki::Error::RequestUnparsed);
        assert_eq!(bootstrap_proof(&pem), Err(expected.clone()));
        assert_eq!(bootstrap_proof_certificate(&pem), Err(expected));
    }

    /// The fixed examples' proofs, both in one request, torn, or under the other's prefix, are
    /// refused with the messages of before the proofs moved to `fleet-protocol`.
    /// Verifies: CLT-modes-and-gateway-bounds, DEV-client-server-own-repositories
    #[test]
    fn a_fixed_proof_both_torn_or_under_the_others_prefix_is_refused_with_its_message() {
        let encoded = |pem: &str, proof| {
            let der = hivevm_pki::csr::der(pem.as_bytes()).expect("one block");
            fleet_protocol::csr::proof(&der, proof)
                .expect("one proof")
                .expect("a proof")
        };
        let bootstrap = encoded(
            include_str!("../../../fleet-protocol/examples/bootstrap-request.pem"),
            Proof::Bootstrap,
        );
        let renewal = encoded(
            include_str!("../../../fleet-protocol/examples/renewal-request.pem"),
            Proof::Renewal,
        );
        let request = |uris: &[String]| {
            let key = KeyPair::generate().expect("key");
            let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
            for uri in uris {
                params
                    .subject_alt_names
                    .push(SanType::URI(uri.clone().try_into().expect("uri")));
            }
            params
                .serialize_request(&key)
                .expect("csr")
                .pem()
                .expect("pem")
        };
        let bootstrap_prefix = fleet_protocol::bootstrap_proof::URI_PREFIX;
        let renewal_prefix = fleet_protocol::renewal::URI_PREFIX;
        let ca = client_ca(30);
        for (case, uris, expected) in [
            (
                "both",
                vec![
                    format!("{bootstrap_prefix}{bootstrap}"),
                    format!("{renewal_prefix}{renewal}"),
                ],
                "the certificate signing request carries both a renewal proof and a bootstrap \
                 proof",
            ),
            (
                "torn",
                vec![format!("{bootstrap_prefix}{}", &bootstrap[..12])],
                "the bootstrap proof does not hold: it does not parse",
            ),
            (
                "a renewal proof under the bootstrap prefix",
                vec![format!("{bootstrap_prefix}{renewal}")],
                "the bootstrap proof does not hold: its signature does not verify with the \
                 certificate's key",
            ),
        ] {
            assert_eq!(
                bootstrap_proof(&request(&uris)).map(|_| ()),
                Err(expected.to_string()),
                "{case}"
            );
        }
        for (case, uris, expected) in [
            (
                "torn",
                vec![format!("{renewal_prefix}{}", &renewal[..12])],
                "the renewal proof does not hold: it does not parse",
            ),
            (
                "a bootstrap proof under the renewal prefix",
                vec![format!("{renewal_prefix}{bootstrap}")],
                "the renewal proof does not hold: its certificate was not issued by this CA",
            ),
        ] {
            assert_eq!(
                ca.renewal_proof(&request(&uris)).map(|_| ()),
                Err(expected.to_string()),
                "{case}"
            );
        }
    }

    /// A request that carries a bootstrap proof beside a renewal proof is refused by every reader
    /// of a proof, the renewal's, the enrolment's and the Gateway route's, though the renewal
    /// proof alone holds (CLT-modes-and-gateway-bounds §21).
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_request_with_both_proofs_is_refused_by_every_reader() {
        use base64::Engine as _;
        let ca = client_ca(30);
        let old_key = KeyPair::generate().expect("old key");
        let old = ca
            .sign(
                &rcgen::CertificateParams::new(Vec::<String>::new())
                    .expect("params")
                    .serialize_request(&old_key)
                    .expect("csr")
                    .pem()
                    .expect("pem"),
                "host-7",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("sign");
        assert!(ca
            .renewal_proof(&renewing(&old.pem, &old_key))
            .expect("the renewal proof alone holds")
            .is_some());
        let bootstrap = format!(
            "{}{}",
            fleet_protocol::bootstrap_proof::URI_PREFIX,
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(
                fleet_protocol::bootstrap_proof::encode(&cert_der(&old.pem), b"sig")
            )
        );
        let both = renewing_beside(&old.pem, &old_key, &[bootstrap]);
        let refused = Err(fleet_protocol::csr::ProofError::BothProofs.to_string());
        assert_eq!(ca.renewal_proof(&both).map(|_| ()), refused);
        assert_eq!(bootstrap_proof(&both).map(|_| ()), refused);
        assert_eq!(bootstrap_proof_certificate(&both).map(|_| ()), refused);
    }

    /// A renewal proof signed with an ECDSA P-256 key holds, the curve every Client makes its key
    /// on, and so does one signed with a P-384 key: each curve's arm of
    /// `hivevm_pki::read::verify` is pinned by name, not by rcgen's default.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_renewal_proof_holds_for_an_old_key_on_p256_and_on_p384() {
        let ca = client_ca(30);
        for curve in [
            &rcgen::PKCS_ECDSA_P256_SHA256,
            &rcgen::PKCS_ECDSA_P384_SHA384,
        ] {
            let old_key = KeyPair::generate_for(curve).expect("old key");
            let old_csr = rcgen::CertificateParams::new(Vec::<String>::new())
                .expect("params")
                .serialize_request(&old_key)
                .expect("csr")
                .pem()
                .expect("pem");
            let old = ca
                .sign(
                    &old_csr,
                    "host-7",
                    &SubjectValues::default(),
                    UseCase::MemberCsr,
                )
                .expect("sign");
            let proven = ca
                .renewal_proof(&renewing(&old.pem, &old_key))
                .unwrap_or_else(|e| panic!("{curve:?}: {e}"))
                .expect("a proof");
            assert_eq!(proven.id, old.facts.id, "{curve:?}");
        }
    }

    /// A renewal proof names the certificate it renews and its host; a proof signed with another
    /// key, or over a certificate of another CA, does not hold, and the issued certificate names
    /// its host and nothing the request asked for.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_renewal_proof_names_the_certificate_and_its_host() {
        let ca = client_ca(30);
        let old_key = KeyPair::generate().expect("old key");
        let params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        let old_csr = params
            .serialize_request(&old_key)
            .expect("csr")
            .pem()
            .expect("pem");
        let old = ca
            .sign(
                &old_csr,
                "host-7",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("sign");
        assert_eq!(old.facts.host.as_deref(), Some("host-7"));

        assert_eq!(ca.renewal_proof(&csr("edge-01")).expect("no proof"), None);
        let proven = ca
            .renewal_proof(&renewing(&old.pem, &old_key))
            .expect("holds")
            .expect("a proof");
        assert_eq!(proven.id, old.facts.id);
        assert_eq!(proven.host.as_deref(), Some("host-7"));
        let renewed = ca
            .sign(
                &renewing(&old.pem, &old_key),
                "host-7",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("sign");
        let renewed_der = cert_der(&renewed.pem);
        let (_, cert) = X509Certificate::from_der(&renewed_der).expect("parse");
        let names = cert
            .subject_alternative_name()
            .expect("san")
            .expect("san")
            .value
            .general_names
            .len();
        assert_eq!(names, 1, "the proof was copied into the certificate");
        let mut forged = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        forged.subject_alt_names.push(SanType::URI(
            format!("{HOST_URI_PREFIX}host-other")
                .try_into()
                .expect("uri"),
        ));
        let forged = forged
            .serialize_request(&KeyPair::generate().expect("key"))
            .expect("csr")
            .pem()
            .expect("pem");
        assert_eq!(
            ca.sign(
                &forged,
                "host-7",
                &SubjectValues::default(),
                UseCase::MemberCsr
            )
            .expect("sign")
            .facts
            .host
            .as_deref(),
            Some("host-7"),
            "a request named its own host"
        );

        let stranger = KeyPair::generate().expect("stranger");
        assert!(ca.renewal_proof(&renewing(&old.pem, &stranger)).is_err());
        let other = client_ca(30);
        let foreign = other
            .sign(
                &old_csr,
                "host-7",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("sign");
        assert!(ca.renewal_proof(&renewing(&foreign.pem, &old_key)).is_err());
    }

    /// The DER of a PEM certificate.
    fn cert_der(pem: &str) -> Vec<u8> {
        hivevm_tls::certificates(pem.as_bytes()).expect("pem")[0].to_vec()
    }

    /// `victim`'s proof, copied into a request of a key of the attacker's own.
    fn grafted(victim: &str) -> String {
        let victim = hivevm_pki::csr::der(victim.as_bytes()).expect("victim");
        let proof = CertificateSigningRequestParams::from_der(&victim.as_slice().into())
            .expect("victim")
            .params
            .subject_alt_names;
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params.subject_alt_names = proof;
        params
            .serialize_request(&KeyPair::generate().expect("attacker key"))
            .expect("csr")
            .pem()
            .expect("pem")
    }

    /// A request is read from exactly one PEM block. A proof copied from another host's renewal
    /// request into one of the attacker's, with that request after it — behind a prefix one PEM
    /// reader skips and another does not, or as a second block — is refused on every path, never
    /// read as the victim's proof over the attacker's key; and the copy alone does not hold.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    /// Verifies: CLT-modes-and-gateway-bounds
    #[test]
    fn a_proof_and_the_key_it_signs_come_from_one_pem_block() {
        let ca = client_ca(30);
        let old_key = KeyPair::generate().expect("old key");
        let old = ca
            .sign(
                &rcgen::CertificateParams::new(Vec::<String>::new())
                    .expect("params")
                    .serialize_request(&old_key)
                    .expect("csr")
                    .pem()
                    .expect("pem"),
                "host-7",
                &SubjectValues::default(),
                UseCase::MemberCsr,
            )
            .expect("sign");
        let victim = renewing(&old.pem, &old_key);
        let attacker = grafted(&victim);
        let copy = ca.renewal_proof(&attacker).expect_err("a copied proof");
        assert!(copy.contains("does not verify"), "{copy}");

        for crafted in [
            format!("x{attacker}{victim}"),
            format!("{attacker}{victim}"),
        ] {
            let refusals = [
                ca.renewal_proof(&crafted).map(|_| ()),
                ca.sign(
                    &crafted,
                    "host-7",
                    &SubjectValues::default(),
                    UseCase::MemberCsr,
                )
                .map(|_| ()),
                check_claims(&crafted, &[], true),
                enrolment_request(&crafted, &[], true).map(|_| ()),
                bootstrap_proof(&crafted).map(|_| ()),
                bootstrap_proof_certificate(&crafted).map(|_| ()),
            ];
            for refused in refusals {
                let why = refused.expect_err("read past its first block");
                assert!(why.contains("exactly one PEM block"), "{why}");
            }
        }
    }

    /// No code of the Server, of `fleet-core`, of `hivevm-pki` or of the Gateway — its tests
    /// included — reads PEM with a reader of its own but `hivevm_pki::csr::der`: a request is
    /// decoded there alone, so two readers cannot read two requests from one. A certificate's PEM
    /// is read by `hivevm_tls::certificates`, which no request reaches. Every other crate is exempt
    /// by name, so that a crate added later is read or exempt.
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn no_code_reads_a_request_through_another_pem_reader() {
        fn walk(dir: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("src") {
                let path = entry.expect("entry").path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    found.push(path);
                }
            }
        }
        // Split, so that this test does not find itself.
        let readers = [
            concat!("CertificateSigningRequestParams", "::from_pem"),
            concat!("x509_parser", "::pem"),
            concat!("parse_x509", "_pem"),
            concat!("Pem", "::read"),
            concat!("pem", "::parse"),
            concat!("from_pem", "_slice"),
        ];
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crates");
        const TREES: [&str; 6] = [
            "fleet-protocol/src",
            "fleet-server/src",
            "fleet-server-ha/src",
            "fleet-core/src",
            "hivevm-pki/src",
            "fleet-agent/src/gateway",
        ];
        // No request reaches these: the TLS crate reads certificates, the rest read no PEM.
        const EXEMPT: [&str; 8] = [
            "fleet-tools",
            "hivevm-archive",
            "hivevm-nofollow",
            "hivevm-opamp",
            "hivevm-opamp-connect",
            "hivevm-release",
            "hivevm-tls",
            "hivevm-transport",
        ];
        let read: Vec<&str> = TREES
            .iter()
            .map(|tree| tree.split('/').next().expect("a crate"))
            .collect();
        let left_out = source::crates_left_out(crates, &read, &EXEMPT);
        assert!(left_out.is_empty(), "name each crate: {left_out:#?}");
        let the_reader = crates.join("hivevm-pki/src/csr.rs");
        let mut files = Vec::new();
        for tree in TREES {
            walk(&crates.join(tree), &mut files);
        }
        assert!(files.contains(&the_reader), "{files:#?}");
        let mut broken = Vec::new();
        for file in files.iter().filter(|file| **file != the_reader) {
            let code = std::fs::read_to_string(file).expect("read");
            for reader in readers {
                if code.contains(reader) {
                    broken.push(format!("{}: {reader}", file.display()));
                }
            }
        }
        assert!(broken.is_empty(), "{broken:#?}");
    }

    /// Writes a CA's files and the `[enrolment]` naming them.
    fn enrolment_with(
        dir: &std::path::Path,
        cert_pem: &str,
        key_pem: &str,
    ) -> crate::trust::sections::EnrolmentConfig {
        std::fs::write(dir.join("bootstrap-ca.pem"), cert_pem).expect("write");
        std::fs::write(dir.join("bootstrap-ca-key.pem"), key_pem).expect("write");
        crate::trust::sections::EnrolmentConfig {
            bootstrap_ca_file: Some(dir.join("bootstrap-ca.pem")),
            bootstrap_ca_key_file: Some(dir.join("bootstrap-ca-key.pem")),
            bootstrap_ca_key_label: None,
            max_pending_per_bootstrap: crate::trust::enrolment::DEFAULT_MAX_PENDING_PER_BOOTSTRAP,
            token_listen: None,
        }
    }

    /// The Server refuses a bootstrap CA key that is not the certificate's, or that is the client
    /// CA's; without a key it issues nothing (SEC-admission-bootstrap-ca-optional §17).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_bootstrap_ca_key_must_be_its_own_and_its_certificates() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = ca();
        let (_, other_key) = ca();
        let mismatched = enrolment_with(dir.path(), &cert_pem, &other_key);
        let Err(err) = BootstrapCa::from_config(&mismatched, None) else {
            panic!("a key of another certificate was accepted");
        };
        assert!(err.contains("is not the key of"), "{err}");

        let enrolment = enrolment_with(dir.path(), &cert_pem, &key_pem);
        let client_dir = tempfile::tempdir().expect("tempdir");
        let (client_cert, _) = ca();
        std::fs::write(client_dir.path().join("ca.pem"), client_cert).expect("write");
        std::fs::write(client_dir.path().join("ca-key.pem"), &key_pem).expect("write");
        let client_ca: ClientCaConfig = toml::from_str(&format!(
            "cert_file = {:?}\nkey_file = {:?}\n",
            client_dir.path().join("ca.pem").display().to_string(),
            client_dir.path().join("ca-key.pem").display().to_string(),
        ))
        .expect("client ca config");
        let Err(err) = BootstrapCa::from_config(&enrolment, Some(&client_ca)) else {
            panic!("the client CA's key was accepted as the bootstrap CA's");
        };
        assert!(err.contains("client CA's key"), "{err}");

        assert!(BootstrapCa::from_config(&enrolment, None)
            .expect("loads")
            .is_some());
        let without_key = crate::trust::sections::EnrolmentConfig {
            bootstrap_ca_key_file: None,
            bootstrap_ca_key_label: None,
            ..enrolment
        };
        assert!(BootstrapCa::from_config(&without_key, None)
            .expect("loads")
            .is_none());
    }

    /// What the bootstrap CA signs is a client-authentication leaf of the subject asked for, with
    /// a key of its own (SEC-enrolment-bootstrap-or-token §3).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_bootstrap_certificate_is_a_client_leaf_of_the_named_subject() {
        use crate::trust::bootstrap::{Attribute, BootstrapSigner as _};
        use rcgen::PublicKeyData as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = ca();
        let signer =
            BootstrapCa::from_config(&enrolment_with(dir.path(), &cert_pem, &key_pem), None)
                .expect("loads")
                .expect("a key");
        let now = 1_800_000_000_000;
        let pair = signer
            .sign(
                &[
                    (Attribute::Organization, "Kunde GmbH".to_string()),
                    (Attribute::CommonName, "fleet bootstrap".to_string()),
                ],
                now,
                now + 86_400_000,
                "twelve chars",
            )
            .expect("signed");
        let der = hivevm_tls::certificates(pair.certificate_pem.as_bytes()).expect("pem");
        let (_, cert) = X509Certificate::from_der(der[0].as_ref()).expect("parse");
        assert_eq!(
            cert.subject().to_string(),
            "O=Kunde GmbH, CN=fleet bootstrap"
        );
        assert!(!cert.is_ca());
        let eku = cert
            .extended_key_usage()
            .expect("eku")
            .expect("present")
            .value;
        assert!(eku.client_auth && !eku.server_auth);
        assert_eq!(
            cert.validity().not_after.timestamp() * 1000,
            (now + 86_400_000) as i64
        );
        let opened =
            fleet_protocol::pkcs12::file::open(&pair.pkcs12, "twelve chars").expect("opens");
        let key = KeyPair::try_from(opened.private_key_der.as_slice()).expect("key");
        assert_eq!(
            cert.public_key().raw,
            key.subject_public_key_info().as_slice()
        );
    }

    /// The key the Server makes for a bootstrap certificate is ECDSA P-256, whatever rcgen's
    /// default is (SEC-enrolment-bootstrap-or-token §3 and OPS-operator-program-fleetctl §5).
    /// Verifies: SEC-enrolment-bootstrap-or-token, OPS-operator-program-fleetctl
    #[test]
    fn a_bootstrap_certificate_s_key_is_ecdsa_p256() {
        use crate::trust::bootstrap::{Attribute, BootstrapSigner as _};
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = ca();
        let signer =
            BootstrapCa::from_config(&enrolment_with(dir.path(), &cert_pem, &key_pem), None)
                .expect("loads")
                .expect("a key");
        let now = 1_800_000_000_000;
        let pair = signer
            .sign(
                &[(Attribute::CommonName, "fleet bootstrap".to_string())],
                now,
                now + 86_400_000,
                "twelve chars",
            )
            .expect("signed");
        let opened =
            fleet_protocol::pkcs12::file::open(&pair.pkcs12, "twelve chars").expect("opens");
        let key = KeyPair::try_from(opened.private_key_der.as_slice()).expect("key");
        assert_eq!(key.algorithm(), &rcgen::PKCS_ECDSA_P256_SHA256);
    }

    /// The key is not handed back in PEM: it is in a PKCS#12 file with its certificate, which
    /// opens under the password to exactly the two (SEC-enrolment-bootstrap-or-token §3).
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_password_seals_the_key_with_its_certificate() {
        use crate::trust::bootstrap::{Attribute, BootstrapSigner as _};
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = ca();
        let signer =
            BootstrapCa::from_config(&enrolment_with(dir.path(), &cert_pem, &key_pem), None)
                .expect("loads")
                .expect("a key");
        let now = 1_800_000_000_000;
        let pair = signer
            .sign(
                &[(Attribute::CommonName, "fleet bootstrap".to_string())],
                now,
                now + 86_400_000,
                "twelve chars",
            )
            .expect("signed");
        let opened =
            fleet_protocol::pkcs12::file::open(&pair.pkcs12, "twelve chars").expect("opens");
        let der = hivevm_tls::certificates(pair.certificate_pem.as_bytes()).expect("pem");
        assert_eq!(
            opened.certificate_der,
            der[0].as_ref(),
            "the certificate signed"
        );
        assert!(fleet_protocol::pkcs12::file::open(
            &opened_file_again(&signer, now),
            "wrong password!"
        )
        .is_err());
    }

    fn opened_file_again(signer: &BootstrapCa, now: u64) -> Vec<u8> {
        use crate::trust::bootstrap::{Attribute, BootstrapSigner as _};
        signer
            .sign(
                &[(Attribute::CommonName, "fleet bootstrap".to_string())],
                now,
                now + 86_400_000,
                "twelve chars",
            )
            .expect("signed")
            .pkcs12
    }

    fn six_values() -> SubjectValues {
        SubjectValues {
            country: "AT".to_string(),
            state: "Oberösterreich".to_string(),
            locality: "Linz".to_string(),
            organization: "Kunde GmbH".to_string(),
            organizational_unit: "Werk Nord".to_string(),
            organization_identifier: "6f1c0b9e-2a4d-4c55-9b1e-0d2f3a4b5c6d".to_string(),
        }
    }

    /// Each attribute of a subject with its OID and the tag of its string type, in order.
    fn attributes_of(pem: &str) -> Vec<(String, x509_parser::der_parser::asn1_rs::Tag, String)> {
        let der = hivevm_tls::certificates(pem.as_bytes()).expect("pem");
        let (_, cert) = X509Certificate::from_der(der[0].as_ref()).expect("parse");
        cert.subject()
            .iter_attributes()
            .map(|attribute| {
                (
                    attribute.attr_type().to_id_string(),
                    attribute.attr_value().tag(),
                    attribute.as_str().expect("a string").to_string(),
                )
            })
            .collect()
    }

    /// Issued with all six attributes, a bootstrap certificate's subject holds them in the order
    /// C, ST, L, O, OU, organizationIdentifier, CN, the country as a `PrintableString` and every
    /// other value as a `UTF8String`.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_bootstrap_certificate_holds_the_six_attributes_in_order_and_encoding() {
        use crate::trust::bootstrap::{BootstrapSigner as _, Subject};
        use x509_parser::der_parser::asn1_rs::Tag;
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = ca();
        let signer =
            BootstrapCa::from_config(&enrolment_with(dir.path(), &cert_pem, &key_pem), None)
                .expect("loads")
                .expect("a key");
        let values = six_values();
        let subject = Subject {
            country: Some(values.country.clone()),
            state: Some(values.state.clone()),
            locality: Some(values.locality.clone()),
            organization: Some(values.organization.clone()),
            organizational_unit: Some(values.organizational_unit.clone()),
            organization_identifier: Some(values.organization_identifier.clone()),
        };
        let now = 1_800_000_000_000;
        let pair = signer
            .sign(
                &subject.attributes("fleet bootstrap").expect("valid"),
                now,
                now + 86_400_000,
                "twelve chars",
            )
            .expect("signed");
        assert_eq!(
            pair.subject,
            "C=AT, ST=Oberösterreich, L=Linz, O=Kunde GmbH, OU=Werk Nord, \
             organizationIdentifier=6f1c0b9e-2a4d-4c55-9b1e-0d2f3a4b5c6d, CN=fleet bootstrap",
            "the subject as the record and the list show it"
        );
        let utf8 = Tag::Utf8String;
        assert_eq!(
            attributes_of(&pair.certificate_pem),
            vec![
                (
                    "2.5.4.6".to_string(),
                    Tag::PrintableString,
                    "AT".to_string()
                ),
                ("2.5.4.8".to_string(), utf8, values.state.clone()),
                ("2.5.4.7".to_string(), utf8, values.locality.clone()),
                ("2.5.4.10".to_string(), utf8, values.organization.clone()),
                (
                    "2.5.4.11".to_string(),
                    utf8,
                    values.organizational_unit.clone()
                ),
                (
                    "2.5.4.97".to_string(),
                    utf8,
                    values.organization_identifier.clone()
                ),
                ("2.5.4.3".to_string(), utf8, "fleet bootstrap".to_string()),
            ]
        );
    }

    /// The host certificate carries the values it is signed with — the bootstrap certificate's
    /// — in the same order and encoding, and nothing of the request's subject.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_host_certificate_carries_the_values_and_ignores_the_requests_subject() {
        use x509_parser::der_parser::asn1_rs::Tag;
        let key = KeyPair::generate().expect("client key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        for (kind, value) in [
            (rcgen::DnType::CountryName, "DE"),
            (rcgen::DnType::OrganizationName, "Another Customer"),
            (rcgen::DnType::OrganizationalUnitName, "Elsewhere"),
            (rcgen::DnType::CommonName, "edge-01"),
        ] {
            params.distinguished_name.push(kind, value);
        }
        let csr = params
            .serialize_request(&key)
            .expect("csr")
            .pem()
            .expect("pem");
        let values = six_values();
        let signed = client_ca(90)
            .sign(&csr, "host-1", &values, UseCase::MemberCsr)
            .expect("signed");
        assert_eq!(signed.facts.subject_values, values);
        let attributes = attributes_of(&signed.pem);
        let oids: Vec<&str> = attributes.iter().map(|(oid, _, _)| oid.as_str()).collect();
        assert_eq!(
            oids,
            ["2.5.4.6", "2.5.4.8", "2.5.4.7", "2.5.4.10", "2.5.4.11", "2.5.4.97", "2.5.4.3"]
        );
        assert_eq!(attributes[0].1, Tag::PrintableString);
        assert!(
            attributes[6].2.ends_with(" Certificate"),
            "the common name is the CA's: {}",
            attributes[6].2
        );
        for (_, _, value) in &attributes {
            assert!(
                !["DE", "Another Customer", "Elsewhere", "edge-01"].contains(&value.as_str()),
                "the request's {value:?} was copied"
            );
        }
    }

    /// The subject a bootstrap certificate from any CA carries is read under the rules it is
    /// issued by: an attribute twice, a wrong string type, a malformed country, a value out of
    /// bounds and a missing organization or organizational unit are refused, naming the
    /// attribute; other attributes and the common name are passed over.
    /// Verifies: SEC-enrolment-bootstrap-or-token, CLT-modes-and-gateway-bounds
    #[test]
    fn a_bootstrap_subject_is_carried_only_when_well_formed() {
        let read = |entries: Vec<(rcgen::DnType, rcgen::DnValue)>| {
            let key = KeyPair::generate().expect("key");
            let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
            for (kind, value) in entries {
                params.distinguished_name.push(kind, value);
            }
            let cert = params.self_signed(&key).expect("signed");
            let (_, parsed) = X509Certificate::from_der(cert.der()).expect("parse");
            carried_subject(parsed.subject())
        };
        let utf8 = |value: &str| rcgen::DnValue::Utf8String(value.to_string());
        let printable = |value: &str| {
            rcgen::DnValue::PrintableString(
                rcgen::string::PrintableString::try_from(value).expect("printable"),
            )
        };
        let carried = read(vec![
            (rcgen::DnType::CountryName, printable("AT")),
            (rcgen::DnType::OrganizationName, utf8("Kunde GmbH")),
            // An older PKI's PrintableString is taken for a value that is not the country.
            (rcgen::DnType::OrganizationalUnitName, printable("Wien")),
            (rcgen::DnType::CustomDnType(vec![2, 5, 4, 5]), utf8("SN-1")),
            (rcgen::DnType::CommonName, utf8("bootstrap of Kunde")),
        ])
        .expect("well-formed");
        assert_eq!(
            carried,
            SubjectValues {
                country: "AT".to_string(),
                organization: "Kunde GmbH".to_string(),
                organizational_unit: "Wien".to_string(),
                ..SubjectValues::default()
            },
            "serialNumber and the common name are not carried; a PrintableString OU is"
        );
        for (entries, named) in [
            (
                // rcgen keeps one value per type, so the second OU goes in under its OID.
                vec![
                    (rcgen::DnType::OrganizationalUnitName, utf8("Wien")),
                    (rcgen::DnType::CustomDnType(vec![2, 5, 4, 11]), utf8("Linz")),
                ],
                "organizational_unit",
            ),
            (vec![(rcgen::DnType::CountryName, utf8("AT"))], "country"),
            (
                vec![(rcgen::DnType::CountryName, printable("at"))],
                "country",
            ),
            (
                vec![(rcgen::DnType::CountryName, printable("AUT"))],
                "country",
            ),
            (
                vec![(
                    rcgen::DnType::OrganizationName,
                    rcgen::DnValue::BmpString(
                        rcgen::string::BmpString::try_from("Kunde GmbH").expect("bmp"),
                    ),
                )],
                "organization",
            ),
            (
                vec![(rcgen::DnType::LocalityName, utf8(&"x".repeat(65)))],
                "locality",
            ),
            (
                vec![(
                    rcgen::DnType::CustomDnType(vec![2, 5, 4, 97]),
                    utf8("a\u{1b}b"),
                )],
                "organization_identifier",
            ),
        ] {
            let refused = read(entries).expect_err("refused");
            assert!(refused.starts_with(named), "{refused} names {named}");
        }
        for (entries, refusal) in [
            (
                vec![(rcgen::DnType::OrganizationName, utf8("Kunde GmbH"))],
                "organizational_unit is missing",
            ),
            (
                vec![(rcgen::DnType::OrganizationalUnitName, utf8("Wien"))],
                "organization is missing",
            ),
            (
                vec![(rcgen::DnType::CommonName, utf8("bootstrap"))],
                "organization is missing",
            ),
        ] {
            assert_eq!(read(entries).expect_err("refused"), refusal);
        }
    }

    /// A classical client CA and an ML-DSA one in `dir`, with `client_ca_file` holding both: what
    /// `[client_ca]` and `[tls]` name for a Server that signs both kinds.
    fn both_cas(
        dir: &std::path::Path,
    ) -> (
        ClientCaConfig,
        crate::trust::sections::TlsConfig,
        crate::test_support::ml_dsa_pki::MlDsaCa,
    ) {
        let (cert_pem, key_pem) = named_ca("Fleet Client CA");
        let ml_dsa = crate::test_support::ml_dsa_pki::MlDsaCa::new("Fleet ML-DSA Client CA");
        let mut config = client_ca_config(dir, &cert_pem, &key_pem);
        std::fs::write(dir.join("client-ca-ml-dsa.pem"), &ml_dsa.cert_pem).expect("write");
        std::fs::write(dir.join("client-ca-ml-dsa-key.pem"), &ml_dsa.key_pem).expect("write");
        config.cert_file_ml_dsa = Some(dir.join("client-ca-ml-dsa.pem"));
        config.key_file_ml_dsa = Some(dir.join("client-ca-ml-dsa-key.pem"));
        std::fs::write(
            dir.join("client-cas.pem"),
            format!("{cert_pem}{}", ml_dsa.cert_pem),
        )
        .expect("write");
        let tls: crate::trust::sections::TlsConfig = toml::from_str(&format!(
            "cert_file = \"c.pem\"\nkey_file = \"k.pem\"\nclient_ca_file = {:?}\n",
            dir.join("client-cas.pem")
        ))
        .expect("tls");
        (config, tls, ml_dsa)
    }

    /// A request for an ML-DSA-65 key is signed with the ML-DSA client CA, a classical one with the
    /// classical CA, each a client-authentication leaf with the carried values and the host.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_request_is_signed_by_the_ca_of_its_keys_kind() {
        use crate::test_support::ml_dsa_pki;
        let dir = tempfile::tempdir().expect("tempdir");
        let (config, tls, _) = both_cas(dir.path());
        let ca = ClientCa::for_server(&config, &tls, None, true).expect("both CAs");
        let (request, _) = ml_dsa_pki::request("edge-01");
        assert_eq!(ca.requested_kind(&request), Ok(KeyKind::MlDsa65));
        let signed = ca
            .sign(&request, "host-1", &six_values(), UseCase::MemberCsr)
            .expect("signed");
        assert_eq!(
            ca.issuer_kind(&signed.facts.id.issuer),
            Some(KeyKind::MlDsa65)
        );
        assert_eq!(signed.facts.host.as_deref(), Some("host-1"));
        assert_eq!(signed.facts.subject_values, six_values());
        let der = cert_der(&signed.pem);
        let certificate = hivevm_pki::read::certificate(&der).expect("ML-DSA-65 leaf");
        assert!(crate::trust::ca::is_client_auth_leaf(&certificate));
        assert_eq!(
            certificate.public_key().algorithm.algorithm.to_id_string(),
            hivevm_pki::ml_dsa::ID_ML_DSA_65
        );
        let classical = csr("edge-01");
        assert_eq!(ca.requested_kind(&classical), Ok(KeyKind::Classical));
        let signed = ca
            .sign(&classical, "host-1", &six_values(), UseCase::MemberCsr)
            .expect("signed");
        assert_eq!(
            ca.issuer_kind(&signed.facts.id.issuer),
            Some(KeyKind::Classical)
        );
    }

    /// A request for an ML-DSA-65 key to a Server without an ML-DSA client CA, and one for an
    /// ML-DSA-44 or ML-DSA-87 key to any, is refused naming why, and nothing is signed.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_request_whose_kind_has_no_ca_or_of_another_set_is_refused() {
        // A request of another parameter set: an ML-DSA-65 request whose algorithm identifiers,
        // of its key and of its signature, name that set. Its key is read by its identifier first.
        fn of_set(last_arc: u8) -> String {
            let (pem, _) = crate::test_support::ml_dsa_pki::request("other");
            let mut der = hivevm_pki::csr::der(pem.as_bytes()).expect("der");
            let id = [
                0x06, 0x09, 0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 0x12,
            ];
            let mut renamed = 0;
            for at in 0..der.len() - id.len() {
                if der[at..at + id.len()] == id {
                    der[at + id.len() - 1] = last_arc;
                    renamed += 1;
                }
            }
            assert_eq!(renamed, 2, "the key's and the signature's identifier");
            hivevm_pki::ml_dsa::request_pem(&der).expect("pem")
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca("Fleet Client CA");
        let classical =
            ClientCa::from_config(&client_ca_config(dir.path(), &cert_pem, &key_pem), true)
                .expect("classical CA");
        let (request, _) = crate::test_support::ml_dsa_pki::request("edge-01");
        assert_eq!(
            classical.requested_kind(&request),
            Err(NO_ML_DSA_CA.to_string())
        );
        assert_eq!(
            classical.sign(&request, "host-1", &six_values(), UseCase::MemberCsr),
            Err(NO_ML_DSA_CA.to_string())
        );
        let (config, tls, _) = both_cas(dir.path());
        let both = ClientCa::for_server(&config, &tls, None, true).expect("both CAs");
        for (request, set) in [(of_set(0x11), "ML-DSA-44"), (of_set(0x13), "ML-DSA-87")] {
            let refused = both.requested_kind(&request).expect_err("refused");
            assert!(refused.contains(set), "{refused}");
            let refused = both
                .sign(&request, "host-1", &six_values(), UseCase::MemberCsr)
                .expect_err("refused");
            assert!(refused.contains(set), "{refused}");
        }
    }

    /// An ML-DSA request's claims, its enrolment fingerprint and its renewal proof are read as a
    /// classical one's are.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_ml_dsa_request_is_read_as_a_classical_one() {
        use crate::test_support::ml_dsa_pki;
        let dir = tempfile::tempdir().expect("tempdir");
        let (config, tls, ml_dsa) = both_cas(dir.path());
        let ca = ClientCa::for_server(&config, &tls, None, true).expect("both CAs");
        let (claiming, _) = ml_dsa_pki::request(UID);
        assert!(check_claims(&claiming, &uid_bytes(), true).is_ok());
        let refused = check_claims(&claiming, &[0; 16], true).expect_err("another identity");
        assert!(refused.contains("claims the instance_uid"), "{refused}");
        let enrolling = enrolment_request(&claiming, &[], true).expect("enrolment request");
        assert_eq!(enrolling.subject, format!("CN={UID}"));
        let signed = ca
            .sign(
                &claiming,
                "host-1",
                &six_values(),
                UseCase::EnrolmentApproval,
            )
            .expect("signed");
        assert_eq!(enrolling.key_fingerprint, signed.facts.key_fingerprint);
        // A proof signed with an ML-DSA-65 key holds, and names the certificate it renews.
        let held = ml_dsa.host("host-1");
        let held_der = cert_der(&held.cert_pem);
        let (renewal, _) = ml_dsa_pki::renewal_request(&held_der, |message| {
            ml_dsa_pki::ml_dsa_signs(&held.key_pem, message)
        });
        let renewed = ca.renewal_proof(&renewal).expect("holds").expect("a proof");
        assert_eq!(renewed.id, facts(&held_der).expect("facts").id);
        // One signed with another key does not.
        let (forged, _) = ml_dsa_pki::renewal_request(&held_der, |message| {
            ml_dsa_pki::ml_dsa_signs(&ml_dsa_pki::key_pem(), message)
        });
        assert!(ca.renewal_proof(&forged).is_err());
    }

    /// While `[client_ca]` names its ML-DSA pair, `client_ca_file` holds every CA it signs with;
    /// a pair whose key is not the certificate's, or not ML-DSA-65, fails the start naming it.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn the_ml_dsa_client_ca_is_refused_unless_it_is_whole_and_trusted() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (config, tls, _) = both_cas(dir.path());
        let (cert_pem, _) = named_ca("Fleet Client CA");
        std::fs::write(dir.path().join("client-cas.pem"), cert_pem).expect("write");
        let Err(refused) = ClientCa::for_server(&config, &tls, None, true) else {
            panic!("a CA outside client_ca_file");
        };
        assert!(refused.contains("[client_ca] cert_file"), "{refused}");
        assert!(refused.contains("client_ca_file"), "{refused}");
        let other = crate::test_support::ml_dsa_pki::MlDsaCa::new("Other");
        std::fs::write(dir.path().join("client-ca-ml-dsa-key.pem"), &other.key_pem).expect("write");
        let Err(refused) = ClientCa::from_config(&config, true) else {
            panic!("another key");
        };
        assert!(refused.contains("key_file_ml_dsa"), "{refused}");
        let (_, classical_key) = named_ca("Other");
        std::fs::write(dir.path().join("client-ca-ml-dsa-key.pem"), classical_key).expect("write");
        let Err(refused) = ClientCa::from_config(&config, true) else {
            panic!("a classical key");
        };
        assert!(
            refused.contains("key_file_ml_dsa") && refused.contains("no ML-DSA-65 key"),
            "{refused}"
        );
    }

    /// Signs `request` with `ca` and asserts that the certificate ends `days` after the moment it
    /// was issued, give or take the second X.509 rounds its end to.
    fn assert_ends_days_after_issue(ca: &ClientCa, request: &str, days: i64) {
        let before = time::OffsetDateTime::now_utc();
        let signed = ca
            .sign(request, "host-1", &six_values(), UseCase::MemberCsr)
            .expect("signed");
        let after = time::OffsetDateTime::now_utc();
        let der = cert_der(&signed.pem);
        let not_after = hivevm_pki::read::certificate(&der)
            .expect("leaf")
            .validity()
            .not_after
            .to_datetime();
        let life = time::Duration::days(days);
        assert!(
            not_after >= before + life - time::Duration::seconds(1) && not_after <= after + life,
            "ends {not_after}, issued between {before} and {after}"
        );
    }

    /// A `[client_ca]` with `validity_days = 90`, the bound, issues a classical client certificate
    /// that ends 90 days after it is issued.
    /// Verifies: SEC-enrolment-bootstrap-or-token, Q-7
    #[test]
    fn a_classical_client_certificate_ends_90_days_after_issue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca("Fleet Client CA");
        let mut config = client_ca_config(dir.path(), &cert_pem, &key_pem);
        config.validity_days = crate::trust::sections::MAX_CLIENT_CERTIFICATE_DAYS;
        std::fs::write(dir.path().join("client-cas.pem"), &cert_pem).expect("write");
        let tls: crate::trust::sections::TlsConfig = toml::from_str(&format!(
            "cert_file = \"c.pem\"\nkey_file = \"k.pem\"\nclient_ca_file = {:?}\n",
            dir.path().join("client-cas.pem")
        ))
        .expect("tls");
        let ca = ClientCa::for_server(&config, &tls, None, true).expect("client CA");
        assert_ends_days_after_issue(&ca, &csr("edge-01"), 90);
    }

    /// The ML-DSA client CA takes the same `validity_days`: at the bound, it issues an ML-DSA-65
    /// client certificate that ends 90 days after it is issued.
    /// Verifies: SEC-enrolment-bootstrap-or-token, Q-7
    #[test]
    fn an_ml_dsa_client_certificate_ends_90_days_after_issue() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut config, tls, _) = both_cas(dir.path());
        config.validity_days = crate::trust::sections::MAX_CLIENT_CERTIFICATE_DAYS;
        let ca = ClientCa::for_server(&config, &tls, None, true).expect("both CAs");
        let (request, _) = crate::test_support::ml_dsa_pki::request("edge-01");
        assert_eq!(ca.requested_kind(&request), Ok(KeyKind::MlDsa65));
        assert_ends_days_after_issue(&ca, &request, 90);
    }

    /// The subject of an ML-DSA-65 client certificate, DER: the six values of [`six_values`] in
    /// certificate order, the country a `PrintableString` and the rest `UTF8String`s, then the
    /// common name the ML-DSA client CA's name gives, each in an RDN of its own.
    const ML_DSA_SUBJECT: &str = concat!(
        "3081b8310b30090603550406130241543118301606035504080c0f4f626572c3b673746572726569",
        "6368310d300b06035504070c044c696e7a31133011060355040a0c0a4b756e646520476d62483112",
        "3010060355040b0c095765726b204e6f7264312d302b06035504610c2436663163306239652d3261",
        "34642d346335352d396231652d3064326633613462356336643128302606035504030c1f466c6565",
        "74204d4c2d44534120436c69656e74204365727469666963617465",
    );

    /// The subject alternative names of an ML-DSA-65 client certificate for `host-1`, DER: the
    /// host's URI alone.
    const ML_DSA_SAN: &str = "301d861b75726e3a6f70616d702d666c6565743a686f73743a686f73742d31";

    /// What an ML-DSA-65 client certificate the Server signs is made of keeps the shape it had
    /// before its names moved into `hivevm-pki`: the subject byte for byte, and the same as the
    /// classical construction gives the same values; the issuer the CA's subject; the host's URI as
    /// the one name; and the extensions in `rcgen`'s order with their criticality.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn an_ml_dsa_client_certificate_keeps_its_names_and_extensions() {
        use x509_parser::extensions::ParsedExtension;
        let dir = tempfile::tempdir().expect("tempdir");
        let (config, tls, ml_dsa) = both_cas(dir.path());
        let ca = ClientCa::for_server(&config, &tls, None, true).expect("both CAs");
        let (request, _) = crate::test_support::ml_dsa_pki::request("edge-01");
        let signed = ca
            .sign(&request, "host-1", &six_values(), UseCase::MemberCsr)
            .expect("signed");
        let der = cert_der(&signed.pem);
        let (_, leaf) = X509Certificate::from_der(&der).expect("parses");
        let subject = hex::encode(leaf.subject().as_raw());
        let ca_der = cert_der(&ml_dsa.cert_pem);
        let (_, ca_cert) = X509Certificate::from_der(&ca_der).expect("CA parses");
        assert_eq!(leaf.issuer().as_raw(), ca_cert.subject().as_raw());

        // The classical construction of the same values under the same common name.
        let leaf_name = fleet_protocol::naming::leaf_common_name("Fleet ML-DSA Client CA");
        let mut params = rcgen::CertificateParams::default();
        params.distinguished_name = distinguished_name(
            &crate::trust::bootstrap::carried_attributes(&six_values(), &leaf_name),
        )
        .expect("a name");
        let classical = params
            .self_signed(&KeyPair::generate().expect("key"))
            .expect("classical");
        let (_, classical) = X509Certificate::from_der(classical.der()).expect("parses");
        assert_eq!(leaf.subject().as_raw(), classical.subject().as_raw());

        let mut extensions = Vec::new();
        let mut sans = 0;
        for extension in leaf.extensions() {
            if let ParsedExtension::SubjectAlternativeName(_) = extension.parsed_extension() {
                assert_eq!(hex::encode(extension.value), ML_DSA_SAN);
                sans += 1;
            }
            extensions.push((extension.oid.to_id_string(), extension.critical));
        }
        assert_eq!(subject, ML_DSA_SUBJECT);
        assert_eq!(
            extensions,
            [
                ("2.5.29.17", false),
                ("2.5.29.15", true),
                ("2.5.29.37", false),
                ("2.5.29.14", false),
                ("2.5.29.19", true),
            ]
            .map(|(oid, critical)| (oid.to_string(), critical))
        );
        assert_eq!(sans, 1);
    }

    /// Without ML-DSA-65, as a build without the `post-quantum` feature answers, the CA refuses
    /// its ML-DSA pair, and either lone key of it, naming the first key set and the feature, in
    /// the text a build without the feature gives today; the files are not read.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_ml_dsa_65_the_client_ca_refuses_its_ml_dsa_pair_naming_the_feature() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (mut config, tls, _) = both_cas(dir.path());
        let refusal = |key: &str| {
            format!(
                "{key} is set, and this Server is built without the post-quantum feature, so it \
                 can neither serve nor sign ML-DSA-65 — run a release build, build with \
                 --features post-quantum, or remove the key"
            )
        };
        let pair = refusal("[client_ca] cert_file_ml_dsa");
        assert_eq!(
            ClientCa::from_config(&config, false).err(),
            Some(pair.clone())
        );
        assert_eq!(
            ClientCa::for_server(&config, &tls, None, false).err(),
            Some(pair)
        );
        for (cert, key, named) in [
            (true, false, "[client_ca] cert_file_ml_dsa"),
            (false, true, "[client_ca] key_file_ml_dsa"),
        ] {
            config.cert_file_ml_dsa = cert.then(|| dir.path().join("absent.pem"));
            config.key_file_ml_dsa = key.then(|| dir.path().join("absent-key.pem"));
            assert_eq!(
                ClientCa::from_config(&config, false).err(),
                Some(refusal(named))
            );
        }
    }

    /// Without ML-DSA-65 the Server treats an ML-DSA request as a build without the feature
    /// does today: read as a classical one, it does not parse, so it is neither signed, nor
    /// filed, nor searched for claims. An ML-DSA CA in `client_ca_file` is not told apart: it is
    /// known as classical. With ML-DSA-65 the same CA is known as ML-DSA.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_ml_dsa_65_an_ml_dsa_request_and_ca_are_treated_as_today() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca("Fleet Client CA");
        let config = client_ca_config(dir.path(), &cert_pem, &key_pem);
        let ml_dsa = crate::test_support::ml_dsa_pki::MlDsaCa::new("Fleet ML-DSA Client CA");
        std::fs::write(
            dir.path().join("client-cas.pem"),
            format!("{cert_pem}{}", ml_dsa.cert_pem),
        )
        .expect("write");
        let tls: crate::trust::sections::TlsConfig = toml::from_str(&format!(
            "cert_file = \"c.pem\"\nkey_file = \"k.pem\"\nclient_ca_file = {:?}\n",
            dir.path().join("client-cas.pem")
        ))
        .expect("tls");
        let issuer = {
            let der = cert_der(&ml_dsa.cert_pem);
            let (_, ca) = X509Certificate::from_der(&der).expect("CA");
            hivevm_pki::name_hash(ca.subject().as_raw())
        };
        let (request, _) = crate::test_support::ml_dsa_pki::request(UID);
        let absent = ClientCa::for_server(&config, &tls, None, false).expect("classical CA");
        assert_eq!(absent.issuer_kind(&issuer), Some(KeyKind::Classical));
        for refused in [
            absent.requested_kind(&request).map(|_| ()),
            absent
                .sign(&request, "host-1", &six_values(), UseCase::MemberCsr)
                .map(|_| ()),
            absent.renewal_proof(&request).map(|_| ()),
            check_claims(&request, &uid_bytes(), false),
            enrolment_request(&request, &[], false).map(|_| ()),
        ] {
            let refused = refused.expect_err("not read");
            assert!(
                refused.starts_with("the certificate signing request does not parse"),
                "{refused}"
            );
        }
        let present = ClientCa::for_server(&config, &tls, None, true).expect("classical CA");
        assert_eq!(present.issuer_kind(&issuer), Some(KeyKind::MlDsa65));
        assert_eq!(
            present.requested_kind(&request),
            Err(NO_ML_DSA_CA.to_string())
        );
    }

    /// Without an ML-DSA pair, a `[client_ca]` CA that `client_ca_file` does not hold still starts,
    /// as before (SEC-post-quantum-hybrid §35).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn without_an_ml_dsa_pair_a_ca_outside_client_ca_file_starts() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (cert_pem, key_pem) = named_ca("Fleet Client CA");
        let config = client_ca_config(dir.path(), &cert_pem, &key_pem);
        let (other, _) = named_ca("Another CA");
        std::fs::write(dir.path().join("client-cas.pem"), other).expect("write");
        let tls: crate::trust::sections::TlsConfig = toml::from_str(&format!(
            "cert_file = \"c.pem\"\nkey_file = \"k.pem\"\nclient_ca_file = {:?}\n",
            dir.path().join("client-cas.pem")
        ))
        .expect("tls");
        assert!(ClientCa::for_server(&config, &tls, None, true).is_ok());
    }
}
