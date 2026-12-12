//! ML-DSA-65 CAs and the certificates they issue, built with `hivevm-pki` on its own subject and
//! name types as the Server's own ML-DSA client CA builds them (SEC-agent-plane-ml-dsa-chains §3,
//! DEV-post-quantum-in-tls-pki §4), on the ML-DSA-65 the one test build carries
//! (DEV-post-quantum-in-tls-pki §6): the unit tests of the Server, its integration tests and the
//! Client's interop test each take the part they need.
#![allow(dead_code)]

use std::time::{Duration, SystemTime};

use hivevm_pki::issue::Role;
use hivevm_pki::ml_dsa::{AltName, Authority, Leaf, MlDsaKey, Subject};

/// A year, the life of every CA here.
const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// The PEM of a certificate (DER).
#[must_use]
pub fn pem(der: &[u8]) -> String {
    hivevm_pki::ml_dsa::certificate_pem(der).expect("pem")
}

/// A subject of `attributes`, each an attribute type in dotted form and its value as a
/// `UTF8String`, in certificate order.
fn subject(attributes: &[(&str, &str)]) -> Subject {
    let mut subject = Subject::new();
    for (oid, value) in attributes {
        subject.push_utf8(oid, value);
    }
    subject
}

/// The attribute types of the subjects here.
const CN: &str = "2.5.4.3";
const O: &str = "2.5.4.10";
const OU: &str = "2.5.4.11";

/// An ML-DSA-65 CA, self-signed, with its certificate and key as PEM.
pub struct MlDsaCa {
    pub cert_pem: String,
    pub key_pem: String,
    authority: Authority,
}

/// A certificate an [`MlDsaCa`] issued and its key, PEM.
pub struct Issued {
    pub cert_pem: String,
    pub key_pem: String,
}

impl MlDsaCa {
    /// A CA named `CN=<common_name>`.
    #[must_use]
    pub fn new(common_name: &str) -> Self {
        let key = MlDsaKey::generate().expect("ML-DSA-65 key");
        let key_pem = key.to_pkcs8_pem().expect("key PEM").to_string();
        let authority = Authority::self_signed(
            key,
            &subject(&[(CN, common_name)]),
            SystemTime::now() + YEAR,
        )
        .expect("ML-DSA CA");
        MlDsaCa {
            cert_pem: pem(authority.certificate()),
            key_pem,
            authority,
        }
    }

    /// A leaf of `role` for a fresh ML-DSA-65 key, named `subject` with the names `names`, that
    /// lives `life`.
    fn issue(&self, role: Role, subject: Subject, names: Vec<AltName>, life: Duration) -> Issued {
        let key = MlDsaKey::generate().expect("ML-DSA-65 key");
        let der = self
            .authority
            .issue(Leaf {
                role,
                subject,
                names,
                key: key.spki().expect("spki"),
                skew: Duration::from_secs(60),
                not_after: SystemTime::now() + life,
            })
            .expect("leaf");
        Issued {
            cert_pem: pem(&der),
            key_pem: key.to_pkcs8_pem().expect("key PEM").to_string(),
        }
    }

    /// A server certificate for `localhost` and `127.0.0.1`.
    #[must_use]
    pub fn server(&self) -> Issued {
        self.issue(
            Role::Server,
            subject(&[(CN, "localhost")]),
            vec![
                AltName::Dns("localhost".to_string()),
                AltName::Ip([127, 0, 0, 1].into()),
            ],
            YEAR,
        )
    }

    /// A host certificate naming `host` as the Server's signer does
    /// (SEC-bootstrap-certificates-and-enrolment §11), living `life`.
    #[must_use]
    pub fn host_for(&self, host: &str, life: Duration) -> Issued {
        self.issue(
            Role::Client,
            // In certificate order: what `O=Acme,OU=Vienna,CN=host` reads in RFC 4514's.
            subject(&[(CN, "host"), (OU, "Vienna"), (O, "Acme")]),
            vec![AltName::Uri(format!("urn:opamp-fleet:host:{host}"))],
            life,
        )
    }

    /// A host certificate naming `host`, living a day.
    #[must_use]
    pub fn host(&self, host: &str) -> Issued {
        self.host_for(host, Duration::from_secs(24 * 60 * 60))
    }
}

/// A fresh ML-DSA-65 key, PKCS#8 PEM.
#[must_use]
pub fn key_pem() -> String {
    MlDsaKey::generate()
        .expect("ML-DSA-65 key")
        .to_pkcs8_pem()
        .expect("key PEM")
        .to_string()
}

/// A request for a fresh ML-DSA-65 key named `CN=<common_name>`, PEM, and the key, PEM.
#[must_use]
pub fn request(common_name: &str) -> (String, String) {
    let key = MlDsaKey::generate().expect("ML-DSA-65 key");
    let der = hivevm_pki::ml_dsa::build_request(&key, &subject(&[(CN, common_name)]), &[])
        .expect("request");
    (
        hivevm_pki::ml_dsa::request_pem(&der).expect("pem"),
        key.to_pkcs8_pem().expect("key PEM").to_string(),
    )
}

/// A request for a fresh ML-DSA-65 key that carries a renewal proof of the certificate
/// `renewed_der`, signed by `sign` with that certificate's key (CLT-modes-and-gateway §18), PEM,
/// and the new key, PEM.
#[must_use]
pub fn renewal_request(renewed_der: &[u8], sign: impl Fn(&[u8]) -> Vec<u8>) -> (String, String) {
    use base64::Engine as _;
    use sha2::{Digest as _, Sha256};
    let key = MlDsaKey::generate().expect("ML-DSA-65 key");
    let signature = sign(&fleet_core::renewal::statement(&Sha256::digest(
        key.spki().expect("spki"),
    )));
    let proof = format!(
        "{}{}",
        fleet_core::renewal::URI_PREFIX,
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(fleet_core::renewal::encode(renewed_der, &signature))
    );
    let der = hivevm_pki::ml_dsa::build_request(&key, &subject(&[(CN, "renewal")]), &[proof])
        .expect("request");
    (
        hivevm_pki::ml_dsa::request_pem(&der).expect("pem"),
        key.to_pkcs8_pem().expect("key PEM").to_string(),
    )
}

/// What an ML-DSA-65 key in PEM signs `message` into, for a renewal proof.
#[must_use]
pub fn ml_dsa_signs(key_pem: &str, message: &[u8]) -> Vec<u8> {
    hivevm_pki::key::Key::from_pem(key_pem)
        .expect("key")
        .sign(message)
        .expect("sign")
}
