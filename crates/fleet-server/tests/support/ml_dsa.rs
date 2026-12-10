//! ML-DSA-65 CAs and the certificates they issue, built with `fleet-core` and `x509-cert` as the
//! Server's own ML-DSA client CA builds them (SEC-agent-plane-ml-dsa-chains §3), on the ML-DSA-65
//! of `fleet-pki`, which the one test build carries (DEV-post-quantum-in-tls-pki §6): the unit
//! tests of the Server, its integration tests and the Client's interop test each take the part
//! they need.
#![allow(dead_code)]

use std::str::FromStr as _;
use std::time::{Duration, SystemTime};

use fleet_pki::issue::Role;
use fleet_pki::ml_dsa::{Authority, Leaf, MlDsaKey};
use x509_cert::der::asn1::{Ia5String, OctetString};
use x509_cert::der::pem::LineEnding;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::name::Name;

/// A year, the life of every CA here.
const YEAR: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// The PEM of a certificate (DER).
#[must_use]
pub fn pem(der: &[u8]) -> String {
    x509_cert::der::pem::encode_string("CERTIFICATE", LineEnding::LF, der).expect("pem")
}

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
        let subject = Name::from_str(&format!("CN={common_name}")).expect("name");
        let authority =
            Authority::self_signed(key, subject, SystemTime::now() + YEAR).expect("ML-DSA CA");
        MlDsaCa {
            cert_pem: pem(authority.certificate()),
            key_pem,
            authority,
        }
    }

    /// A leaf of `role` for a fresh ML-DSA-65 key, named `subject` with the names `names`, that
    /// lives `life`.
    fn issue(&self, role: Role, subject: &str, names: Vec<GeneralName>, life: Duration) -> Issued {
        let key = MlDsaKey::generate().expect("ML-DSA-65 key");
        let der = self
            .authority
            .issue(Leaf {
                role,
                subject: Name::from_str(subject).expect("name"),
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
            "CN=localhost",
            vec![
                GeneralName::DnsName(Ia5String::new("localhost").expect("dns")),
                GeneralName::IpAddress(OctetString::new(vec![127, 0, 0, 1]).expect("ip")),
            ],
            YEAR,
        )
    }

    /// A host certificate naming `host` as the Server's signer does
    /// (SEC-bootstrap-certificates-and-enrolment §11), living `life`.
    #[must_use]
    pub fn host_for(&self, host: &str, life: Duration) -> Issued {
        let uri = format!("urn:opamp-fleet:host:{host}");
        self.issue(
            Role::Client,
            "O=Acme,OU=Vienna,CN=host",
            vec![GeneralName::UniformResourceIdentifier(
                Ia5String::new(&uri).expect("uri"),
            )],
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
    let der = fleet_pki::ml_dsa::build_request(
        &key,
        Name::from_str(&format!("CN={common_name}")).expect("name"),
        &[],
    )
    .expect("request");
    (
        x509_cert::der::pem::encode_string("CERTIFICATE REQUEST", LineEnding::LF, &der)
            .expect("pem"),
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
    let der = fleet_pki::ml_dsa::build_request(
        &key,
        Name::from_str("CN=renewal").expect("name"),
        &[proof],
    )
    .expect("request");
    (
        x509_cert::der::pem::encode_string("CERTIFICATE REQUEST", LineEnding::LF, &der)
            .expect("pem"),
        key.to_pkcs8_pem().expect("key PEM").to_string(),
    )
}

/// What an ML-DSA-65 key in PEM signs `message` into, for a renewal proof.
#[must_use]
pub fn ml_dsa_signs(key_pem: &str, message: &[u8]) -> Vec<u8> {
    fleet_pki::key::Key::from_pem(key_pem)
        .expect("key")
        .sign(message)
        .expect("sign")
}
