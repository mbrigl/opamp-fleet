//! The certificates the ML-DSA tests of `hivevm-opamp` build: ML-DSA-65 ones with `x509-cert` and
//! `ml-dsa`, classical ones with `rcgen` (SEC-agent-plane-ml-dsa-chains §3). Included by the test
//! files that need them, each of which uses a part.
#![allow(dead_code)]

use std::str::FromStr as _;
use std::time::Duration;

use hivevm_tls::Identity;
use ml_dsa::signature::Keypair as _;
use ml_dsa::MlDsa65;
use ring::rand::SecureRandom as _;
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::builder::{Builder as _, CertificateBuilder};
use x509_cert::der::asn1::Ia5String;
use x509_cert::der::oid::db::rfc5280::{ID_KP_CLIENT_AUTH, ID_KP_SERVER_AUTH};
use x509_cert::der::pem::LineEnding;
use x509_cert::der::EncodePem as _;
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{BasicConstraints, ExtendedKeyUsage, SubjectAltName};
use x509_cert::ext::{Extension, ToExtension as _};
use x509_cert::name::Name;
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use x509_cert::time::Validity;
use x509_cert::TbsCertificate;

/// What a certificate is for, which decides its extensions.
#[derive(Clone, Copy)]
pub enum Role {
    Ca,
    Server,
    Client,
}

/// A profile of exactly the extensions a fleet certificate of `role` carries.
struct Profile {
    issuer: Name,
    subject: Name,
    role: Role,
}

impl BuilderProfile for Profile {
    fn get_issuer(&self, _subject: &Name) -> Name {
        self.issuer.clone()
    }

    fn get_subject(&self) -> Name {
        self.subject.clone()
    }

    fn build_extensions(
        &self,
        _spk: SubjectPublicKeyInfoRef<'_>,
        _issuer_spk: SubjectPublicKeyInfoRef<'_>,
        tbs: &TbsCertificate,
    ) -> x509_cert::builder::Result<Vec<Extension>> {
        let subject = tbs.subject();
        let mut extensions = Vec::new();
        let constraints = BasicConstraints {
            ca: matches!(self.role, Role::Ca),
            path_len_constraint: matches!(self.role, Role::Ca).then_some(0),
        };
        extensions.push(constraints.to_extension(subject, &extensions)?);
        let usage = match self.role {
            Role::Ca => return Ok(extensions),
            Role::Server => ID_KP_SERVER_AUTH,
            Role::Client => ID_KP_CLIENT_AUTH,
        };
        extensions.push(ExtendedKeyUsage(vec![usage]).to_extension(subject, &extensions)?);
        if matches!(self.role, Role::Server) {
            let name = GeneralName::DnsName(Ia5String::new("localhost").expect("a name"));
            extensions.push(SubjectAltName(vec![name]).to_extension(subject, &extensions)?);
        }
        Ok(extensions)
    }
}

/// A fresh ML-DSA-65 key from a random seed.
pub fn ml_dsa_key() -> ml_dsa::SigningKey<MlDsa65> {
    let mut seed = [0u8; 32];
    ring::rand::SystemRandom::new()
        .fill(&mut seed)
        .expect("a seed");
    ml_dsa::SigningKey::<MlDsa65>::from_seed(&seed.into())
}

/// `key` as PKCS#8 in the `seed` form, in PEM.
pub fn key_pem(key: &ml_dsa::SigningKey<MlDsa65>) -> Vec<u8> {
    use ml_dsa::pkcs8::EncodePrivateKey as _;
    let der = key.to_pkcs8_der().expect("PKCS#8");
    x509_cert::der::pem::encode_string("PRIVATE KEY", LineEnding::LF, der.as_bytes())
        .expect("PEM")
        .into_bytes()
}

/// An ML-DSA-65 CA: its certificate, its key and its name.
pub struct MlDsaCa {
    pub cert_pem: Vec<u8>,
    pub key: ml_dsa::SigningKey<MlDsa65>,
    pub name: Name,
}

impl MlDsaCa {
    pub fn new(common_name: &str) -> Self {
        let key = ml_dsa_key();
        let name = Name::from_str(&format!("CN={common_name}")).expect("a name");
        let cert = build(&key, &key, name.clone(), name.clone(), Role::Ca);
        Self {
            cert_pem: cert,
            key,
            name,
        }
    }

    /// A certificate of `role` for a key of its own, and that key, signed by this CA.
    pub fn issue(&self, common_name: &str, role: Role) -> Identity {
        let key = ml_dsa_key();
        let subject = Name::from_str(&format!("CN={common_name}")).expect("a name");
        let cert_pem = build(&key, &self.key, self.name.clone(), subject, role);
        Identity {
            cert_pem,
            key_pem: key_pem(&key).into(),
        }
    }
}

/// The certificate of `subject_key`'s public key, issued by `issuer` and signed with
/// `issuer_key`, in PEM.
pub fn build(
    subject_key: &ml_dsa::SigningKey<MlDsa65>,
    issuer_key: &ml_dsa::SigningKey<MlDsa65>,
    issuer: Name,
    subject: Name,
    role: Role,
) -> Vec<u8> {
    let spki = SubjectPublicKeyInfoOwned::from_key(&subject_key.verifying_key()).expect("SPKI");
    let mut serial = [0u8; 16];
    ring::rand::SystemRandom::new()
        .fill(&mut serial)
        .expect("a serial");
    serial[0] &= 0x7f;
    serial[0] |= 0x01;
    let builder = CertificateBuilder::new(
        Profile {
            issuer,
            subject,
            role,
        },
        SerialNumber::new(&serial).expect("a serial"),
        Validity::from_now(Duration::from_secs(3600)).expect("a validity"),
        spki,
    )
    .expect("a builder");
    builder
        .build::<_, ml_dsa::Signature<MlDsa65>>(issuer_key)
        .expect("a certificate")
        .to_pem(LineEnding::LF)
        .expect("PEM")
        .into_bytes()
}

/// A classical CA of `rcgen`, and identities it issues.
pub struct ClassicalCa {
    pub cert_pem: String,
    pub key_pem: String,
}

impl ClassicalCa {
    pub fn new() -> Self {
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let mut params =
            rcgen::CertificateParams::new(vec!["classical-ca".to_string()]).expect("params");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        let cert = params.self_signed(&key).expect("a CA");
        Self {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        }
    }

    pub fn issue(&self, name: &str) -> Identity {
        let ca_key = rcgen::KeyPair::from_pem(&self.key_pem).expect("the CA key");
        let issuer = rcgen::Issuer::from_ca_cert_pem(&self.cert_pem, ca_key).expect("an issuer");
        let key = rcgen::KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a key");
        let cert = rcgen::CertificateParams::new(vec![name.to_string()])
            .expect("params")
            .signed_by(&key, &issuer)
            .expect("a certificate");
        Identity {
            cert_pem: cert.pem().into_bytes(),
            key_pem: key.serialize_pem().into_bytes().into(),
        }
    }
}
