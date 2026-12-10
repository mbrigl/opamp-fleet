//! The listeners' TLS material (SEC-tls13-bounded-input-capped-waits,
//! SEC-admission-bootstrap-ca-optional), read from the files `[tls]`, `[rest.tls]` and
//! `[enrolment]` name and handed to `fleet-transport`'s listener (DEV-ten-crates-drivers-apart §6).
//!
//! What is the Server's here is which material and why. The Agent plane requires a client
//! certificate in the handshake, verified against the client CA and, while `[enrolment]` is set,
//! the bootstrap CA. The Operator plane serves `[rest.tls]`'s certificate, or without it the same
//! one, and asks for none: a browser reaches it with a password ([`crate::api`]). Which CA issued the certificate a connection
//! carries decides what it may do, and [`Issuers`] tells the two apart.

use std::path::Path;

use fleet_pki::name_hash;
use fleet_pki::read::Ca;
use fleet_tls::Identity;
use fleet_transport::server::listen::{ClientAuth, ServerTls};
use x509_parser::prelude::{FromDer, X509Certificate};

use crate::config::{EnrolmentConfig, RestTlsConfig, TlsConfig};
use crate::revocation::{Authority, CertId, SubjectValues};

/// The material each plane serves with, and who issued what the Agent plane admits.
pub struct PlaneTls {
    pub agent: ServerTls,
    pub operator: ServerTls,
    /// The enrolment listener's: the Agent plane's certificates and keys, and no client
    /// certificate asked (SEC-enrolment-by-token §1).
    pub enrolment: ServerTls,
    pub issuers: Issuers,
    /// The CAs whose certificates can be revoked (SEC-admission-bootstrap-ca-optional §27).
    pub authorities: Vec<Authority>,
}

/// The CAs of both files. A member is only a certificate issued directly by a CA of
/// `client_ca_file` — named as its issuer and signed with its key. With a bootstrap CA any other —
/// one from the bootstrap CA, or from an intermediate below either, whatever it is named — may
/// only enrol, so a chain cannot lift a bootstrap certificate into the fleet; without one it fails
/// admission (SEC-admission-bootstrap-ca-optional §17). Issuers that name no client CA, as an
/// admission built without the Server's TLS has, leave membership to the handshake.
#[derive(Clone, Debug, Default)]
pub struct Issuers {
    /// The CAs of `client_ca_file`.
    members: Vec<Ca>,
    /// The CAs of `bootstrap_ca_file`.
    bootstrap: Vec<Ca>,
}

/// What the certificate a connection carries makes it (SEC-admission-bootstrap-ca-optional).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Peer {
    /// A certificate from the client CA: a member of the fleet.
    Member,
    /// A bootstrap certificate: it may only enrol.
    Enrolling {
        subject: String,
        /// The values an approval carries into the host certificate, or why its subject breaks
        /// the rules they are issued by (CLT-modes-and-gateway §23).
        carried: Box<Result<SubjectValues, String>>,
        /// SHA-256 of the certificate, hex.
        fingerprint: String,
        /// Its issuer and serial: the serial as the bootstrap record keys it (`ca::facts`), and the
        /// pair as the revocation list names it.
        id: CertId,
    },
}

impl Issuers {
    /// What `certificate` (DER, already verified by the handshake) makes its connection.
    #[must_use]
    pub fn classify(&self, certificate: &[u8]) -> Peer {
        // The handshake verified it, so it parses; a certificate that does not is no member.
        let Ok((_, parsed)) = X509Certificate::from_der(certificate) else {
            return enrolling(certificate);
        };
        let member = self.members.is_empty() || self.members.iter().any(|ca| ca.issued(&parsed));
        if member {
            return Peer::Member;
        }
        enrolling(certificate)
    }

    /// Whether a bootstrap CA is configured, so that a certificate no client CA issued directly
    /// makes an enrolment connection rather than failing admission
    /// (SEC-admission-bootstrap-ca-optional §17).
    #[must_use]
    pub fn has_bootstrap_ca(&self) -> bool {
        !self.bootstrap.is_empty()
    }

    /// What a bootstrap certificate (DER) an enrolment request proves says about itself
    /// (CLT-modes-and-gateway §21 and §22), when a CA of `bootstrap_ca_file` issued it directly — named as its
    /// issuer and signed with its key — and it passes what the handshake checks of one: a leaf
    /// (no `CA:TRUE`) whose extended key usage, where it names one, includes `clientAuth`, valid
    /// now. The proof carries no chain, so a certificate below an intermediate cannot be told from
    /// one the CA never issued.
    ///
    /// # Errors
    /// Returns why the certificate is not one, for the `BadRequest` that refuses its proof.
    pub fn bootstrap_issued(&self, certificate: &[u8]) -> Result<Peer, String> {
        let (_, parsed) = X509Certificate::from_der(certificate)
            .map_err(|_| "its certificate does not parse".to_string())?;
        if !self.bootstrap.iter().any(|ca| ca.issued(&parsed)) {
            return Err("its certificate was not issued by the bootstrap CA".to_string());
        }
        if !is_client_auth_leaf(&parsed) {
            return Err("its certificate is no client-authentication leaf".to_string());
        }
        if !parsed.validity().is_valid() {
            return Err("its certificate is not valid now".to_string());
        }
        Ok(enrolling(certificate))
    }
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

/// What a bootstrap certificate (DER) makes the request it carries or proves: its subject, the
/// values an approval carries, its fingerprint and its issuer and serial.
#[must_use]
pub fn enrolling(certificate: &[u8]) -> Peer {
    use sha2::{Digest, Sha256};
    let fingerprint = hex::encode(Sha256::digest(certificate));
    match X509Certificate::from_der(certificate) {
        Ok((_, parsed)) => {
            let (issuer, serial) = fleet_pki::read::id(&parsed);
            Peer::Enrolling {
                subject: crate::ca::name_text(parsed.subject()),
                carried: Box::new(crate::ca::carried_subject(parsed.subject())),
                fingerprint,
                id: CertId { issuer, serial },
            }
        }
        Err(_) => Peer::Enrolling {
            subject: String::new(),
            carried: Box::new(Err("the certificate does not parse".to_string())),
            fingerprint,
            id: CertId {
                issuer: String::new(),
                serial: String::new(),
            },
        },
    }
}

/// The material both planes serve with: `[tls]`'s on the Agent plane, and on the Operator plane
/// `operator`'s — `[rest.tls]` — or, without it, `[tls]`'s as well (SEC-tls13-bounded-input-capped-waits).
///
/// # Errors
/// Returns an error naming the file that cannot be read or holds nothing usable, or a `[rest.tls]`
/// pair whose key does not match its certificate, and refuses a bootstrap CA that shares a subject
/// with the client CA, since the two could not be told apart.
///
/// `ml_dsa_65` is whether the build serves ML-DSA-65, as [`fleet_tls::ml_dsa::available`]
/// answers (DEV-post-quantum-in-tls-pki §5). Without it a `[tls]` `_ml_dsa` key is refused, and
/// no CA of `client_ca_file` is told apart as an ML-DSA CA, as in a build without the feature.
pub fn server_tls(
    tls: &TlsConfig,
    operator: Option<&RestTlsConfig>,
    enrolment: Option<&EnrolmentConfig>,
    ml_dsa_65: bool,
) -> Result<PlaneTls, String> {
    let identity = identity(&tls.cert_file, &tls.key_file)?;
    let client_ca_file = tls
        .client_ca_file
        .as_ref()
        .ok_or("[tls] client_ca_file is required")?;
    let mut ca_pem = read(client_ca_file)?;
    let client_cas = cas(client_ca_file, &ca_pem)?;
    // An ML-DSA CA must stay its own authority, as the revocation list names a certificate by
    // its issuer's name; two classical CAs of one subject stay allowed for a move to new CA keys
    // (SEC-agent-plane-ml-dsa-chains §4).
    if client_cas.iter().any(|ml_dsa| {
        is_ml_dsa(ml_dsa, ml_dsa_65)
            && client_cas.iter().any(|classical| {
                !is_ml_dsa(classical, ml_dsa_65) && classical.subject == ml_dsa.subject
            })
    }) {
        return Err(format!(
            "[tls] client_ca_file {} holds an ML-DSA CA that shares its subject with a classical \
             CA there — the revocation list names a certificate by its issuer, so each must be \
             its own authority",
            client_ca_file.display()
        ));
    }
    // The configuration's check refuses these first; a caller that skips it is refused here,
    // naming the key that is set.
    for (key, named) in [
        ("[tls] cert_file_ml_dsa", tls.cert_file_ml_dsa.is_some()),
        ("[tls] key_file_ml_dsa", tls.key_file_ml_dsa.is_some()),
    ] {
        if named && !ml_dsa_65 {
            return Err(crate::config::ml_dsa_needs_the_feature(key));
        }
    }
    let ml_dsa_identity = match tls.ml_dsa_pair()? {
        Some((cert_file, key_file)) => {
            // A Gateway refuses its pair alike (SEC-agent-plane-ml-dsa-chains §6, §7).
            if !client_cas.iter().any(|ca| is_ml_dsa(ca, ml_dsa_65)) {
                return Err(format!(
                    "[tls] cert_file_ml_dsa is set while [tls] client_ca_file {} holds no ML-DSA \
                     CA",
                    client_ca_file.display()
                ));
            }
            Some(ml_dsa_identity(cert_file, key_file)?)
        }
        None => None,
    };
    let mut authorities = authorities_of("client", &client_cas);
    let mut issuers = Issuers {
        members: client_cas.clone(),
        bootstrap: Vec::new(),
    };
    // The bootstrap CA joins the Agent plane's roots only where `bootstrap_ca_file` names it
    // (SEC-admission-bootstrap-ca-optional §5, §17).
    if let Some(bootstrap_ca_file) = enrolment.and_then(|e| e.bootstrap_ca_file.as_ref()) {
        let bootstrap_pem = read(bootstrap_ca_file)?;
        let bootstrap_cas = cas(bootstrap_ca_file, &bootstrap_pem)?;
        authorities.extend(authorities_of("bootstrap", &bootstrap_cas));
        if bootstrap_cas.iter().any(|bootstrap| {
            client_cas
                .iter()
                .any(|client| client.subject == bootstrap.subject)
        }) {
            return Err(format!(
                "[enrolment] bootstrap_ca_file {} shares a CA with [tls] client_ca_file — a \
                 bootstrap certificate must be told apart from an issued one",
                bootstrap_ca_file.display()
            ));
        }
        if !ca_pem.ends_with(b"\n") {
            ca_pem.push(b'\n');
        }
        ca_pem.extend_from_slice(&bootstrap_pem);
        issuers.bootstrap = bootstrap_cas;
    }
    let operator = ServerTls {
        ml_dsa_identity: None,
        identity: match operator {
            Some(operator) => operator_identity(operator)?,
            None => identity.clone(),
        },
        client_auth: ClientAuth::None,
    };
    let enrolment = ServerTls {
        ml_dsa_identity: ml_dsa_identity.clone(),
        identity: identity.clone(),
        client_auth: ClientAuth::None,
    };
    Ok(PlaneTls {
        agent: ServerTls {
            ml_dsa_identity,
            identity,
            client_auth: ClientAuth::Required { ca_pem },
        },
        operator,
        enrolment,
        issuers,
        authorities,
    })
}

/// The `[rest.tls]` pair, read and checked as `[tls]`'s is (SEC-tls13-bounded-input-capped-waits §11). The key is
/// matched against the certificate here rather than when the plane is built, so the refusal
/// names both files.
fn operator_identity(operator: &RestTlsConfig) -> Result<Identity, String> {
    let identity = identity(&operator.cert_file, &operator.key_file)?;
    ServerTls {
        ml_dsa_identity: None,
        identity: identity.clone(),
        client_auth: ClientAuth::None,
    }
    .rustls_config(fleet_tls::ml_dsa::available())
    .map_err(|e| {
        format!(
            "[rest.tls] key_file {} does not serve with cert_file {}: {e}",
            operator.key_file.display(),
            operator.cert_file.display()
        )
    })?;
    Ok(identity)
}

/// A certificate chain and its key, each file read and checked to hold what it is named for.
fn identity(cert_file: &Path, key_file: &Path) -> Result<Identity, String> {
    let cert_pem = read(cert_file)?;
    fleet_tls::certificates(&cert_pem).map_err(|e| in_file(cert_file, &e))?;
    // Read, and parsed, in buffers wiped when they are dropped
    // (SEC-secrets-wiped-client-copies-locked §2).
    let key_pem = zeroize::Zeroizing::new(read(key_file)?);
    fleet_tls::private_key(&key_pem)
        .map(zeroize::Zeroizing::new)
        .map_err(|_| format!("{} contains no private key", key_file.display()))?;
    Ok(Identity { cert_pem, key_pem })
}

/// The Agent plane's ML-DSA pair (SEC-agent-plane-ml-dsa-chains §6): read as the classical one
/// is, and refused unless the key is ML-DSA-65 and the certificate's. Only a build that serves
/// ML-DSA-65 reads it: [`server_tls`] refuses the keys first in any other.
fn ml_dsa_identity(cert_file: &Path, key_file: &Path) -> Result<Identity, String> {
    use fleet_pki::key::Key;
    let identity = identity(cert_file, key_file)?;
    let pem = std::str::from_utf8(&identity.key_pem)
        .map_err(|_| format!("[tls] key_file_ml_dsa {} is no PEM", key_file.display()))?;
    let key = match Key::from_pem(pem)
        .map_err(|e| format!("[tls] key_file_ml_dsa {}: {e}", key_file.display()))?
    {
        Key::MlDsa65(key) => key,
        Key::Classical(_) => {
            return Err(format!(
                "[tls] key_file_ml_dsa {} holds no ML-DSA-65 key",
                key_file.display()
            ))
        }
    };
    let certificate =
        fleet_tls::first_certificate(&identity.cert_pem).map_err(|e| in_file(cert_file, &e))?;
    let (_, parsed) = X509Certificate::from_der(certificate.as_ref())
        .map_err(|e| format!("cannot parse {}: {e}", cert_file.display()))?;
    if parsed.public_key().raw != key.spki()?.as_slice() {
        return Err(format!(
            "[tls] key_file_ml_dsa {} is not the key of cert_file_ml_dsa {}",
            key_file.display(),
            cert_file.display()
        ));
    }
    Ok(identity)
}

/// Whether a CA's key is ML-DSA-65, by the algorithm identifier of its key; never where
/// `ml_dsa_65`, whether the build serves ML-DSA-65, is not, so such a build tells no CA apart by
/// its OID, as a build without the feature never did (DEV-post-quantum-in-tls-pki §5).
#[must_use]
pub fn is_ml_dsa(ca: &Ca, ml_dsa_65: bool) -> bool {
    use x509_parser::prelude::SubjectPublicKeyInfo;
    ml_dsa_65
        && SubjectPublicKeyInfo::from_der(&ca.key).is_ok_and(|(_, key)| {
            fleet_pki::ml_dsa::names_ml_dsa_65(&key.algorithm.algorithm.to_id_string())
        })
}

fn authorities_of(role: &str, cas: &[Ca]) -> Vec<Authority> {
    cas.iter()
        .map(|ca| Authority {
            role: role.to_string(),
            subject: name_hash(&ca.subject),
            name: ca.name.clone(),
        })
        .collect()
}

/// Every certificate in a CA file, read once.
fn cas(path: &Path, pem: &[u8]) -> Result<Vec<Ca>, String> {
    fleet_tls::certificates(pem)
        .map_err(|e| in_file(path, &e))?
        .iter()
        .map(|der| {
            Ca::of(der.as_ref()).map_err(|e| format!("cannot parse {}: {e}", path.display()))
        })
        .collect()
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// What the file *means* is known here and nowhere else, so the wording names it.
fn in_file(path: &Path, error: &str) -> String {
    if error == "no certificates" {
        format!("{} contains no certificates", path.display())
    } else {
        format!("cannot parse {}: {error}", path.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

    /// A CA, with what [`Issuers`] keeps of it.
    fn ca(name: &str, issuer: Option<&Issuer<'_, KeyPair>>) -> (Vec<u8>, Ca, KeyPair) {
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.distinguished_name.push(DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let cert = match issuer {
            None => params.self_signed(&key),
            Some(issuer) => params.signed_by(&key, issuer),
        }
        .expect("ca");
        let parsed = X509Certificate::from_der(cert.der()).expect("parse").1;
        let kept = Ca {
            subject: parsed.subject().as_raw().to_vec(),
            name: parsed.subject().to_string(),
            key: parsed.public_key().raw.to_vec(),
        };
        (cert.der().to_vec(), kept, key)
    }

    /// The PEM form of a certificate.
    fn pem(der: &[u8]) -> String {
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(der);
        let lines: Vec<&str> = encoded
            .as_bytes()
            .chunks(64)
            .map(|line| std::str::from_utf8(line).expect("base64"))
            .collect();
        format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            lines.join("\n")
        )
    }

    /// What the Agent plane serves with when `client` is `client_ca_file` and `bootstrap` is
    /// `[enrolment] bootstrap_ca_file`, read from the files as at startup.
    fn issuers_from_files(client: &[u8], bootstrap: &[u8]) -> Issuers {
        let dir = tempfile::tempdir().expect("tempdir");
        let server = KeyPair::generate().expect("key");
        let server_cert = CertificateParams::new(vec!["localhost".to_string()])
            .expect("params")
            .self_signed(&server)
            .expect("server certificate");
        let path = |name: &str, content: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).expect("write");
            path
        };
        let tls = TlsConfig {
            cert_file_ml_dsa: None,
            key_file_ml_dsa: None,
            cert_file: path("server.pem", &server_cert.pem()),
            key_file: path("server-key.pem", &server.serialize_pem()),
            client_ca_file: Some(path("client-ca.pem", &pem(client))),
        };
        let enrolment = EnrolmentConfig {
            bootstrap_ca_file: Some(path("bootstrap-ca.pem", &pem(bootstrap))),
            bootstrap_ca_key_file: None,
            bootstrap_ca_key_label: None,
            max_pending_per_bootstrap: crate::enrolment::DEFAULT_MAX_PENDING_PER_BOOTSTRAP,
            token_listen: None,
        };
        server_tls(&tls, None, Some(&enrolment), true)
            .expect("server material")
            .issuers
    }

    /// A `[rest.tls]` pair is checked at startup as `[tls]`'s is: a key that does not match its
    /// certificate, or a key file that cannot be read, refuses the start, and the message names
    /// the files (SEC-tls13-bounded-input-capped-waits §11). A matching pair is what the Operator plane serves, while the
    /// Agent plane keeps `[tls]`'s.
    /// Verifies: SEC-tls13-bounded-input-capped-waits
    #[test]
    fn a_rest_tls_pair_is_checked_at_startup_and_served_on_the_operator_plane_alone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = |name: &str, content: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).expect("write");
            path
        };
        let self_signed = |key: &KeyPair| {
            CertificateParams::new(vec!["localhost".to_string()])
                .expect("params")
                .self_signed(key)
                .expect("certificate")
                .pem()
        };
        let (client, _, _) = ca("client CA", None);
        let server = KeyPair::generate().expect("key");
        let tls = TlsConfig {
            cert_file_ml_dsa: None,
            key_file_ml_dsa: None,
            cert_file: path("server.pem", &self_signed(&server)),
            key_file: path("server-key.pem", &server.serialize_pem()),
            client_ca_file: Some(path("client-ca.pem", &pem(&client))),
        };
        let ui = KeyPair::generate().expect("key");
        let other = KeyPair::generate().expect("key");
        let ui_cert = self_signed(&ui);
        let operator = RestTlsConfig {
            cert_file: path("ui.pem", &ui_cert),
            key_file: path("ui-key.pem", &ui.serialize_pem()),
        };

        let planes = server_tls(&tls, Some(&operator), None, true).expect("served");
        assert_eq!(planes.operator.identity.cert_pem, ui_cert.as_bytes());
        assert_eq!(
            planes.agent.identity.cert_pem,
            std::fs::read(&tls.cert_file).expect("read")
        );

        let mismatched = RestTlsConfig {
            cert_file: operator.cert_file.clone(),
            key_file: path("other-key.pem", &other.serialize_pem()),
        };
        let Err(refused) = server_tls(&tls, Some(&mismatched), None, true) else {
            panic!("a key that does not match its certificate is served");
        };
        assert!(
            refused.contains("other-key.pem") && refused.contains("ui.pem"),
            "{refused}"
        );
        let missing = RestTlsConfig {
            cert_file: operator.cert_file.clone(),
            key_file: dir.path().join("absent-key.pem"),
        };
        let Err(refused) = server_tls(&tls, Some(&missing), None, true) else {
            panic!("a key file that cannot be read is served");
        };
        assert!(refused.contains("absent-key.pem"), "{refused}");
    }

    fn leaf(issuer: &Issuer<'_, KeyPair>) -> Vec<u8> {
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.distinguished_name.push(DnType::CommonName, "host");
        params.signed_by(&key, issuer).expect("leaf").der().to_vec()
    }

    /// A bootstrap certificate issued through an intermediate is still no member: with a bootstrap
    /// CA configured, membership is a certificate issued directly by the client CA, and nothing
    /// else (SEC-admission-bootstrap-ca-optional §17).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn a_certificate_not_issued_by_the_client_ca_only_enrols() {
        let (client_der, client_subject, client_key) = ca("client CA", None);
        let client = Issuer::from_ca_cert_der(&client_der.into(), client_key).expect("issuer");
        let (root_der, root_subject, root_key) = ca("bootstrap CA", None);
        let root = Issuer::from_ca_cert_der(&root_der.into(), root_key).expect("issuer");
        let (intermediate_der, _, intermediate_key) = ca("bootstrap intermediate", Some(&root));
        let intermediate =
            Issuer::from_ca_cert_der(&intermediate_der.into(), intermediate_key).expect("issuer");
        let issuers = Issuers {
            members: vec![client_subject],
            bootstrap: vec![root_subject],
        };
        assert_eq!(issuers.classify(&leaf(&client)), Peer::Member);
        assert!(matches!(
            issuers.classify(&leaf(&root)),
            Peer::Enrolling { .. }
        ));
        assert!(
            matches!(
                issuers.classify(&leaf(&intermediate)),
                Peer::Enrolling { .. }
            ),
            "an intermediate lifted a bootstrap certificate into the fleet"
        );
        assert_eq!(
            Issuers::default().classify(&leaf(&intermediate)),
            Peer::Member,
            "without a bootstrap CA the handshake trusts the client CA alone"
        );
    }

    /// An intermediate below the bootstrap CA that copies the client CA's name issues nothing a
    /// member holds: membership is what the client CA's key signed, not a name an issuer can
    /// take (SEC-admission-bootstrap-ca-optional §17).
    /// Verifies: SEC-admission-bootstrap-ca-optional
    #[test]
    fn an_intermediate_named_like_the_client_ca_only_enrols() {
        let (client_der, _, client_key) = ca("client CA", None);
        let (root_der, _, root_key) = ca("bootstrap CA", None);
        let issuers = issuers_from_files(&client_der, &root_der);
        let client = Issuer::from_ca_cert_der(&client_der.into(), client_key).expect("issuer");
        let root = Issuer::from_ca_cert_der(&root_der.into(), root_key).expect("issuer");
        let (forged_der, _, forged_key) = ca("client CA", Some(&root));
        let forged = Issuer::from_ca_cert_der(&forged_der.into(), forged_key).expect("issuer");
        let forged_leaf = leaf(&forged);
        assert_eq!(
            X509Certificate::from_der(&forged_leaf)
                .expect("parse")
                .1
                .issuer(),
            X509Certificate::from_der(&leaf(&client))
                .expect("parse")
                .1
                .issuer(),
            "the intermediate copies the client CA's name"
        );
        assert_eq!(issuers.classify(&leaf(&client)), Peer::Member);
        assert!(
            matches!(issuers.classify(&forged_leaf), Peer::Enrolling { .. }),
            "an intermediate named like the client CA lifted its certificate into the fleet"
        );
    }

    /// Through a Gateway a proven bootstrap certificate is checked as the handshake checks one on
    /// an enrolment connection: issued directly by the bootstrap CA, no CA itself, an extended key
    /// usage that includes `clientAuth` where it names one, and valid now (CLT-modes-and-gateway §21).
    /// Verifies: CLT-modes-and-gateway
    #[test]
    fn a_proven_bootstrap_certificate_is_checked_as_the_handshake_checks_it() {
        use rcgen::ExtendedKeyUsagePurpose as Eku;
        let (root_der, root_subject, root_key) = ca("bootstrap CA", None);
        let root = Issuer::from_ca_cert_der(&root_der.into(), root_key).expect("issuer");
        let (other_der, _, other_key) = ca("bootstrap CA", None);
        let other = Issuer::from_ca_cert_der(&other_der.into(), other_key).expect("issuer");
        let issuers = Issuers {
            members: Vec::new(),
            bootstrap: vec![root_subject],
        };
        let issue = |edit: &dyn Fn(&mut CertificateParams), by: &Issuer<'_, KeyPair>| {
            let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
            params
                .distinguished_name
                .push(DnType::CommonName, "bootstrap");
            params.extended_key_usages = vec![Eku::ClientAuth];
            edit(&mut params);
            params
                .signed_by(&KeyPair::generate().expect("key"), by)
                .expect("certificate")
                .der()
                .to_vec()
        };
        let keep = |_: &mut CertificateParams| {};
        assert!(issuers.bootstrap_issued(&issue(&keep, &root)).is_ok());
        let no_usage = |params: &mut CertificateParams| params.extended_key_usages.clear();
        assert!(
            issuers.bootstrap_issued(&issue(&no_usage, &root)).is_ok(),
            "the handshake takes a certificate that names no extended key usage"
        );
        type Edit<'a> = &'a dyn Fn(&mut CertificateParams);
        let refused: [(Edit<'_>, &str); 4] = [
            (
                &|params| params.extended_key_usages = vec![Eku::ServerAuth],
                "no client-authentication leaf",
            ),
            (
                &|params| params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained),
                "no client-authentication leaf",
            ),
            (
                &|params| {
                    params.not_before = time::OffsetDateTime::now_utc() - time::Duration::days(2);
                    params.not_after = time::OffsetDateTime::now_utc() - time::Duration::days(1);
                },
                "not valid now",
            ),
            (
                &|params| {
                    params.not_before = time::OffsetDateTime::now_utc() + time::Duration::days(1);
                    params.not_after = time::OffsetDateTime::now_utc() + time::Duration::days(2);
                },
                "not valid now",
            ),
        ];
        for (edit, why) in refused {
            let error = issuers
                .bootstrap_issued(&issue(edit, &root))
                .expect_err(why);
            assert!(error.contains(why), "{error}");
        }
        let error = issuers
            .bootstrap_issued(&issue(&keep, &other))
            .expect_err("another key under the CA's name");
        assert!(error.contains("not issued by the bootstrap CA"), "{error}");
    }

    /// `[tls]` with a classical pair, the ML-DSA pair `ml_dsa` (certificate, key) where given, and
    /// `client_cas` as `client_ca_file`, written to `dir`.
    fn ml_dsa_tls(
        dir: &std::path::Path,
        ml_dsa: Option<(&str, &str)>,
        client_cas: &str,
    ) -> TlsConfig {
        let path = |name: &str, content: &str| {
            let path = dir.join(name);
            std::fs::write(&path, content).expect("write");
            path
        };
        let server = KeyPair::generate().expect("key");
        let server_cert = CertificateParams::new(vec!["localhost".to_string()])
            .expect("params")
            .self_signed(&server)
            .expect("server certificate");
        TlsConfig {
            cert_file: path("server.pem", &server_cert.pem()),
            key_file: path("server-key.pem", &server.serialize_pem()),
            client_ca_file: Some(path("client-cas.pem", client_cas)),
            cert_file_ml_dsa: ml_dsa.map(|(cert, _)| path("server-ml-dsa.pem", cert)),
            key_file_ml_dsa: ml_dsa.map(|(_, key)| path("server-ml-dsa-key.pem", key)),
        }
    }

    /// The Agent plane serves the ML-DSA pair beside the classical one, and the Operator plane
    /// never; a pair whose key is not ML-DSA-65 or not its certificate's, or one while
    /// `client_ca_file` holds no ML-DSA CA, fails the start naming the keys.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn the_agent_plane_serves_an_ml_dsa_pair_only_when_it_is_whole() {
        use crate::test_support::ml_dsa_pki::{key_pem, MlDsaCa};
        let dir = tempfile::tempdir().expect("tempdir");
        let ml_dsa = MlDsaCa::new("Fleet ML-DSA CA");
        let server = ml_dsa.server();
        let (classical, _, _) = ca("Fleet Client CA", None);
        let both = format!("{}{}", pem(&classical), ml_dsa.cert_pem);
        let pair = (server.cert_pem.as_str(), server.key_pem.as_str());

        let planes = server_tls(&ml_dsa_tls(dir.path(), Some(pair), &both), None, None, true)
            .expect("served");
        assert_eq!(
            planes
                .agent
                .ml_dsa_identity
                .as_ref()
                .map(|id| id.cert_pem.clone()),
            Some(server.cert_pem.clone().into_bytes())
        );
        assert!(planes.operator.ml_dsa_identity.is_none());
        planes
            .agent
            .rustls_config(true)
            .expect("the Agent plane's TLS");
        assert_eq!(
            planes.authorities.len(),
            2,
            "the ML-DSA CA is a client authority"
        );

        let other = key_pem();
        let refused = server_tls(
            &ml_dsa_tls(dir.path(), Some((&server.cert_pem, &other)), &both),
            None,
            None,
            true,
        )
        .err()
        .expect("another key");
        assert!(
            refused.contains("key_file_ml_dsa") && refused.contains("cert_file_ml_dsa"),
            "{refused}"
        );
        let classical_key = KeyPair::generate().expect("key").serialize_pem();
        let refused = server_tls(
            &ml_dsa_tls(dir.path(), Some((&server.cert_pem, &classical_key)), &both),
            None,
            None,
            true,
        )
        .err()
        .expect("a classical key");
        assert!(refused.contains("no ML-DSA-65 key"), "{refused}");
        let refused = server_tls(
            &ml_dsa_tls(dir.path(), Some(pair), &pem(&classical)),
            None,
            None,
            true,
        )
        .err()
        .expect("no ML-DSA CA");
        assert!(
            refused.contains("[tls] cert_file_ml_dsa") && refused.contains("no ML-DSA CA"),
            "{refused}"
        );
    }

    /// An ML-DSA CA in `client_ca_file` that shares its subject with a classical CA there fails
    /// the start naming the file; two classical CAs of one subject, as a move to new CA keys
    /// holds, start; without an ML-DSA pair the file starts as before.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn an_ml_dsa_ca_must_not_share_its_subject_with_a_classical_one() {
        use crate::test_support::ml_dsa_pki::MlDsaCa;
        let dir = tempfile::tempdir().expect("tempdir");
        let (classical, _, _) = ca("Fleet Client CA", None);
        let (renewed, _, _) = ca("Fleet Client CA", None);
        let twin = MlDsaCa::new("Fleet Client CA");
        let refused = server_tls(
            &ml_dsa_tls(
                dir.path(),
                None,
                &format!("{}{}", pem(&classical), twin.cert_pem),
            ),
            None,
            None,
            true,
        )
        .err()
        .expect("a shared subject");
        assert!(refused.contains("client-cas.pem"), "{refused}");
        let own = MlDsaCa::new("Fleet ML-DSA Client CA");
        for cas in [
            format!("{}{}", pem(&classical), pem(&renewed)),
            format!("{}{}", pem(&classical), own.cert_pem),
        ] {
            server_tls(&ml_dsa_tls(dir.path(), None, &cas), None, None, true).expect("starts");
        }
    }

    /// Without ML-DSA-65, as a build without the feature answers, an ML-DSA CA in
    /// `client_ca_file` is not told apart: one that shares its subject with a classical CA there
    /// starts, as it does in a build without the feature, and no CA reads as ML-DSA. With it the
    /// same file is refused.
    /// Verifies: SEC-agent-plane-ml-dsa-chains, DEV-post-quantum-in-tls-pki
    #[test]
    fn without_ml_dsa_65_an_ml_dsa_ca_is_not_told_apart() {
        use crate::test_support::ml_dsa_pki::MlDsaCa;
        let dir = tempfile::tempdir().expect("tempdir");
        let (classical, _, _) = ca("Fleet Client CA", None);
        let twin = MlDsaCa::new("Fleet Client CA");
        let tls = ml_dsa_tls(
            dir.path(),
            None,
            &format!("{}{}", pem(&classical), twin.cert_pem),
        );
        let planes = server_tls(&tls, None, None, false).expect("starts");
        assert_eq!(planes.issuers.members.len(), 2);
        assert!(planes
            .issuers
            .members
            .iter()
            .all(|ca| !is_ml_dsa(ca, false)));
        assert!(planes.issuers.members.iter().any(|ca| is_ml_dsa(ca, true)));
        planes
            .agent
            .rustls_config(false)
            .expect("the Agent plane's TLS");
        assert!(server_tls(&tls, None, None, true).is_err());
    }

    /// A caller that skips the configuration's check and names a lone `[tls]` `_ml_dsa` key
    /// without ML-DSA-65, as a build without the feature answers, is refused naming that key, not
    /// its twin, with today's text.
    /// Verifies: SEC-agent-plane-ml-dsa-chains, DEV-post-quantum-in-tls-pki
    #[test]
    fn without_ml_dsa_65_a_lone_ml_dsa_key_is_refused_by_its_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (classical, _, _) = ca("Fleet Client CA", None);
        for key in ["cert_file_ml_dsa", "key_file_ml_dsa"] {
            let mut tls = ml_dsa_tls(dir.path(), None, &pem(&classical));
            let named = Some(dir.path().join("ml-dsa.pem"));
            if key == "cert_file_ml_dsa" {
                tls.cert_file_ml_dsa = named;
            } else {
                tls.key_file_ml_dsa = named;
            }
            let refused = server_tls(&tls, None, None, false).err().expect("refused");
            assert_eq!(
                refused,
                format!(
                    "[tls] {key} is set, and this Server is built without the post-quantum \
                     feature, so it can neither serve nor sign ML-DSA-65 — run a release build, \
                     build with --features post-quantum, or remove the key"
                )
            );
        }
    }

    /// A caller that skips the configuration's check and names a lone `[client_ca]` `_ml_dsa`
    /// key in a build without the feature is refused naming that key. The CA decides by the
    /// feature until it takes the capability (docs/plan/pq-one-place, ticket 03).
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(not(feature = "post-quantum"))]
    #[test]
    fn without_the_feature_a_lone_client_ca_ml_dsa_key_is_refused_by_its_name() {
        let dir = tempfile::tempdir().expect("tempdir");
        let at = |name: &str, content: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, content).expect("write");
            path
        };
        let key = rcgen::KeyPair::generate().expect("key");
        let mut params =
            rcgen::CertificateParams::new(vec!["localhost".to_string()]).expect("params");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Fleet Client CA");
        let cert = at("ca.pem", &params.self_signed(&key).expect("cert").pem());
        let key = at("ca-key.pem", &key.serialize_pem());
        let client_ca: crate::config::ClientCaConfig = toml::from_str(&format!(
            "cert_file = {cert:?}\nkey_file = {key:?}\nkey_file_ml_dsa = \"mk.pem\"\n"
        ))
        .expect("[client_ca]");
        let refused = crate::ca::ClientCa::from_config(&client_ca)
            .err()
            .expect("refused");
        assert!(refused.contains("[client_ca] key_file_ml_dsa"), "{refused}");
    }
}
