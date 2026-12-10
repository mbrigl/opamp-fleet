//! The ML-DSA-65 code that links `ml-dsa` and `x509-cert` (SEC-agent-plane-ml-dsa-chains §1 to
//! §5): only a build with `post-quantum` carries this module, and [`super`] calls it.
//!
//! - A key is ML-DSA-65 of FIPS 204, read from and written to PKCS#8 in the `seed` form. Its seed
//!   and its expanded key are wiped on drop, and so is every PEM or DER copy made here
//!   (SEC-secrets-wiped-client-copies-locked). A signature is the pure variant with an empty
//!   context, hedged with randomness from `ring`'s system random source.
//! - A request is read and its self-signature checked with `x509-cert`.
//! - A [`Subject`] and an [`AltName`] are encoded as `x509-cert` names, each attribute in an RDN
//!   of its own, in the string types `rcgen` gives a classical subject.
//! - An ML-DSA CA, only in a build with the feature `issue` as well, builds its own certificate
//!   and its leaves with `x509-cert`, in the shapes `rcgen` gives the classical ones (`issue`): the
//!   leaf of a role, the random serial, the life that starts a little before it is signed.
//! - Every verifier takes ML-DSA-65 alone. A key, a request, a certificate or a signature of
//!   ML-DSA-44 or ML-DSA-87 is refused with a message naming its parameter set.

#[cfg(feature = "issue")]
use std::time::{Duration, SystemTime};

use ml_dsa::signature::rand_core::{TryCryptoRng, TryRng};
use ml_dsa::signature::Keypair as _;
use ml_dsa::MlDsa65;
use ring::rand::SecureRandom as _;
#[cfg(feature = "issue")]
use sha2::{Digest as _, Sha256};
#[cfg(feature = "issue")]
use x509_cert::builder::profile::BuilderProfile;
#[cfg(feature = "issue")]
use x509_cert::builder::CertificateBuilder;
use x509_cert::builder::{Builder, RequestBuilder};
use x509_cert::der::asn1::BitString;
#[cfg(feature = "issue")]
use x509_cert::der::asn1::OctetString;
#[cfg(feature = "issue")]
use x509_cert::der::oid::db::rfc5280::{ID_KP_CLIENT_AUTH, ID_KP_SERVER_AUTH};
use x509_cert::der::oid::AssociatedOid as _;
use x509_cert::der::{Decode as _, Encode as _};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::SubjectAltName;
#[cfg(feature = "issue")]
use x509_cert::ext::pkix::{
    BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages, SubjectKeyIdentifier,
};
#[cfg(feature = "issue")]
use x509_cert::ext::{Extension, ToExtension as _};
use x509_cert::name::{Name, RdnSequence, RelativeDistinguishedName};
use x509_cert::request::{CertReq, ExtensionReq};
#[cfg(feature = "issue")]
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
#[cfg(feature = "issue")]
use x509_cert::time::{Time, Validity};
#[cfg(feature = "issue")]
use x509_cert::{Certificate, TbsCertificate};
use zeroize::Zeroizing;

#[cfg(feature = "issue")]
use crate::issue::{random_serial, Role, CLOCK_SKEW};

use super::{is_ml_dsa_65, MlDsaKey, Request, Subject};
#[cfg(feature = "issue")]
use super::{AltName, Leaf};

/// [`super::verify`] in a build with `post-quantum`.
pub(super) fn verify(spki: &[u8], message: &[u8], signature: &[u8]) -> Result<(), String> {
    if signed_by(&verifying_key(spki)?, message, signature) {
        Ok(())
    } else {
        Err("the ML-DSA-65 signature does not verify".to_string())
    }
}

/// Whether `signature` is an ML-DSA-65 signature over `message` by `key`, in the pure variant
/// with an empty context: the one check of a signature that [`verify`] and
/// [`super::verifies`] share.
pub(super) fn signed_by(
    key: &ml_dsa::VerifyingKey<MlDsa65>,
    message: &[u8],
    signature: &[u8],
) -> bool {
    ml_dsa::Signature::<MlDsa65>::try_from(signature)
        .is_ok_and(|signature| key.verify_with_context(message, b"", &signature))
}

/// The ML-DSA-65 key of the SubjectPublicKeyInfo `spki` (DER).
fn verifying_key(spki: &[u8]) -> Result<ml_dsa::VerifyingKey<MlDsa65>, String> {
    let info = SubjectPublicKeyInfoRef::from_der(spki)
        .map_err(|_| "the public key does not parse".to_string())?;
    if !is_ml_dsa_65(&info.algorithm.oid.to_string(), "the public key")? {
        return Err("the public key is no ML-DSA-65 key".to_string());
    }
    ml_dsa::VerifyingKey::<MlDsa65>::try_from(info)
        .map_err(|_| "the public key is no valid ML-DSA-65 key".to_string())
}

impl MlDsaKey {
    /// A fresh key from a seed of the system's secure random source.
    ///
    /// # Errors
    /// Returns an error when the system has no secure random source.
    pub fn generate() -> Result<Self, String> {
        let mut seed = Zeroizing::new(ml_dsa::Seed::default());
        ring::rand::SystemRandom::new()
            .fill(seed.as_mut_slice())
            .map_err(|_| "no secure random source for an ML-DSA-65 key".to_string())?;
        Ok(Self(Box::new(ml_dsa::SigningKey::from_seed(&seed))))
    }

    /// The key the 32-byte seed `seed` derives (FIPS 204, `ML-DSA.KeyGen_internal`), as
    /// `ml-dsa`'s `SigningKey::from_seed` derives it. The seed is copied once, into a buffer
    /// wiped on drop.
    ///
    /// # Errors
    /// Returns an error when `seed` is not [`super::SEED_LEN`] bytes long.
    pub fn from_seed(seed: &[u8]) -> Result<Self, String> {
        if seed.len() != super::SEED_LEN {
            return Err(format!(
                "a seed is {} bytes, not {}",
                super::SEED_LEN,
                seed.len()
            ));
        }
        let mut held = Zeroizing::new(ml_dsa::Seed::default());
        held.copy_from_slice(seed);
        Ok(Self(Box::new(ml_dsa::SigningKey::from_seed(&held))))
    }

    /// The key a PKCS#8 document (DER) holds in the `seed` form.
    ///
    /// # Errors
    /// Returns why it is not an ML-DSA-65 key in the `seed` form, ML-DSA-44's and ML-DSA-87's
    /// named.
    pub fn from_pkcs8_der(der: &[u8]) -> Result<Self, String> {
        let info = ml_dsa::pkcs8::PrivateKeyInfoRef::try_from(der)
            .map_err(|_| "the key is no PKCS#8 key".to_string())?;
        if !is_ml_dsa_65(&info.algorithm.oid.to_string(), "the key")? {
            return Err("the key is no ML-DSA-65 key".to_string());
        }
        // The private key is the seed alone, `[0] IMPLICIT OCTET STRING` of 32 bytes (RFC 9881),
        // copied into a buffer wiped on drop, so no copy of it is left behind unwiped.
        let seed_form = info.algorithm.parameters.is_none()
            && info.private_key.as_bytes().len() == 34
            && info.private_key.as_bytes()[..2] == [0x80, 0x20];
        if !seed_form {
            return Err("the ML-DSA-65 key is not in the PKCS#8 seed form".to_string());
        }
        let mut seed = Zeroizing::new(ml_dsa::Seed::default());
        seed.copy_from_slice(&info.private_key.as_bytes()[2..]);
        Ok(Self(Box::new(ml_dsa::SigningKey::from_seed(&seed))))
    }

    /// The key as PKCS#8 PEM in the `seed` form, in a buffer wiped on drop.
    ///
    /// # Errors
    /// Returns an error when the key cannot be encoded.
    pub fn to_pkcs8_pem(&self) -> Result<Zeroizing<String>, String> {
        use ml_dsa::pkcs8::EncodePrivateKey as _;
        let der = self
            .0
            .to_pkcs8_der()
            .map_err(|e| format!("cannot encode the ML-DSA-65 key: {e}"))?;
        x509_cert::der::pem::encode_string(
            "PRIVATE KEY",
            x509_cert::der::pem::LineEnding::LF,
            der.as_bytes(),
        )
        .map(Zeroizing::new)
        .map_err(|e| format!("cannot encode the ML-DSA-65 key: {e}"))
    }

    /// The public key, FIPS 204's 1 952 bytes.
    #[must_use]
    pub fn public_key(&self) -> Vec<u8> {
        self.0.verifying_key().encode().to_vec()
    }

    /// The public key as a SubjectPublicKeyInfo (DER), with the identifier of RFC 9881.
    ///
    /// # Errors
    /// Returns an error when the key cannot be encoded.
    pub fn spki(&self) -> Result<Vec<u8>, String> {
        SubjectPublicKeyInfoOwned::from_key(&self.0.verifying_key())
            .and_then(|spki| spki.to_der().map_err(Into::into))
            .map_err(|e| format!("cannot encode the ML-DSA-65 public key: {e}"))
    }

    /// An ML-DSA-65 signature over `message`: the pure variant with an empty context, hedged with
    /// randomness from the system's secure random source.
    ///
    /// # Errors
    /// Returns an error when the system has no secure random source.
    pub fn sign(&self, message: &[u8]) -> Result<Vec<u8>, String> {
        self.0
            .expanded_key()
            .sign_randomized(message, b"", &mut SystemRandom)
            .map(|signature| signature.encode().to_vec())
            .map_err(|_| "cannot sign with the ML-DSA-65 key".to_string())
    }

    /// The signing key itself, for a test of what it wipes.
    #[cfg(test)]
    pub(crate) fn inner(&self) -> &ml_dsa::SigningKey<MlDsa65> {
        &self.0
    }

    /// `builder` signed with this key: the bytes it is to sign signed hedged, then assembled.
    fn build<B: Builder>(&self, mut builder: B) -> Result<B::Output, String> {
        let signer = self.0.expanded_key();
        let tbs = builder
            .finalize(signer)
            .map_err(|e| format!("cannot encode what the ML-DSA-65 key signs: {e}"))?;
        let signature = BitString::from_bytes(&self.sign(&tbs)?)
            .map_err(|e| format!("cannot encode the ML-DSA-65 signature: {e}"))?;
        builder
            .assemble(signature, signer)
            .map_err(|e| format!("cannot assemble what the ML-DSA-65 key signed: {e}"))
    }
}

/// [`super::request`] in a build with `post-quantum`.
pub(super) fn request(der: &[u8]) -> Result<Option<Request>, String> {
    let unparsed = || "the certificate signing request does not parse".to_string();
    let request = CertReq::from_der(der).map_err(|_| unparsed())?;
    // The signature is checked over the encoding read, so the request must be that encoding.
    if request.to_der().map_err(|_| unparsed())? != der {
        return Err(unparsed());
    }
    let key_oid = request.info.public_key.algorithm.oid.to_string();
    if !is_ml_dsa_65(&key_oid, "the request's key")? {
        return Ok(None);
    }
    let algorithm = &request.algorithm;
    if !is_ml_dsa_65(&algorithm.oid.to_string(), "the request's signature")?
        || algorithm.parameters.is_some()
    {
        return Err("an ML-DSA-65 request must be signed with ML-DSA-65".to_string());
    }
    let key = request.info.public_key.to_der().map_err(|_| unparsed())?;
    let signed = request.info.to_der().map_err(|_| unparsed())?;
    let signature = request.signature.as_bytes().ok_or_else(unparsed)?;
    verify(&key, &signed, signature)
        .map_err(|why| format!("the certificate signing request's signature: {why}"))?;
    let mut uris = Vec::new();
    for attribute in request.info.attributes.iter() {
        if attribute.oid != ExtensionReq::OID {
            continue;
        }
        for value in attribute.values.iter() {
            let extensions: ExtensionReq = value.decode_as().map_err(|_| unparsed())?;
            for extension in extensions.0 {
                if extension.extn_id != SubjectAltName::OID {
                    continue;
                }
                let names = SubjectAltName::from_der(extension.extn_value.as_bytes())
                    .map_err(|_| unparsed())?;
                uris.extend(names.0.into_iter().filter_map(|name| match name {
                    GeneralName::UniformResourceIdentifier(uri) => Some(uri.to_string()),
                    _ => None,
                }));
            }
        }
    }
    Ok(Some(Request { key, uris }))
}

/// [`super::build_request`] in a build with `post-quantum`.
pub(super) fn build_request(
    key: &MlDsaKey,
    subject: &Subject,
    uris: &[String],
) -> Result<Vec<u8>, String> {
    let mut builder = RequestBuilder::new(name(subject)?)
        .map_err(|e| format!("cannot build the request: {e}"))?;
    if !uris.is_empty() {
        let names = uris
            .iter()
            .map(|uri| {
                x509_cert::der::asn1::Ia5String::new(uri)
                    .map(GeneralName::UniformResourceIdentifier)
                    .map_err(|_| format!("the URI {uri:?} is no IA5 string"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        builder
            .add_extension(&SubjectAltName(names))
            .map_err(|e| format!("cannot build the request: {e}"))?;
    }
    key.build(builder)?
        .to_der()
        .map_err(|e| format!("cannot encode the request: {e}"))
}

/// The subject `subject` as `x509-cert` encodes it: each attribute in an RDN of its own, in its
/// order and its string type.
///
/// # Errors
/// Returns an error when an identifier is no object identifier, or the subject cannot be encoded.
fn name(subject: &Subject) -> Result<Name, String> {
    use x509_cert::attr::AttributeTypeAndValue;
    use x509_cert::der::asn1::{Any, ObjectIdentifier};
    use x509_cert::der::Tag;
    let unencodable = |e: x509_cert::der::Error| format!("cannot encode the subject: {e}");
    let mut sequence = RdnSequence::default();
    for attribute in subject.attributes() {
        let tag = if attribute.printable {
            Tag::PrintableString
        } else {
            Tag::Utf8String
        };
        let mut rdn = RelativeDistinguishedName::default();
        rdn.insert(AttributeTypeAndValue {
            oid: ObjectIdentifier::new(&attribute.oid).map_err(|e| e.to_string())?,
            value: Any::new(tag, attribute.value.as_bytes()).map_err(unencodable)?,
        })
        .map_err(unencodable)?;
        sequence.push(rdn);
    }
    Name::from_der(&sequence.to_der().map_err(unencodable)?).map_err(unencodable)
}

/// The subject alternative name `name` as `x509-cert` encodes it: a DNS name or a URI as an
/// `IA5String`, an IP address as its four or sixteen octets.
///
/// # Errors
/// Returns the text `x509-cert` refuses a DNS name or a URI outside ASCII with.
#[cfg(feature = "issue")]
fn general_name(name: &AltName) -> Result<GeneralName, String> {
    use x509_cert::der::asn1::Ia5String;
    let encoded = match name {
        AltName::Dns(dns) => Ia5String::new(dns).map(GeneralName::DnsName),
        AltName::Uri(uri) => Ia5String::new(uri).map(GeneralName::UniformResourceIdentifier),
        AltName::Ip(ip) => OctetString::new(match ip {
            std::net::IpAddr::V4(v4) => v4.octets().to_vec(),
            std::net::IpAddr::V6(v6) => v6.octets().to_vec(),
        })
        .map(GeneralName::IpAddress),
    };
    encoded.map_err(|e| e.to_string())
}

/// `der` as PEM under `label`, lines of 64 characters ending in LF.
pub(super) fn pem(label: &str, der: &[u8]) -> Result<String, String> {
    x509_cert::der::pem::encode_string(label, x509_cert::der::pem::LineEnding::LF, der)
        .map_err(|e| e.to_string())
}

/// An ML-DSA-65 CA as a build with `post-quantum` holds it: its certificate, its subject and its
/// key.
#[cfg(feature = "issue")]
pub(crate) struct Held {
    certificate: Vec<u8>,
    subject: Name,
    key: MlDsaKey,
}

#[cfg(feature = "issue")]
impl Held {
    /// [`super::Authority::new`] in a build with `post-quantum`.
    pub(super) fn new(der: &[u8], key: MlDsaKey) -> Result<Self, String> {
        let certificate =
            Certificate::from_der(der).map_err(|_| "the CA certificate does not parse")?;
        let spki = certificate
            .tbs_certificate()
            .subject_public_key_info()
            .to_der()
            .map_err(|_| "the CA certificate does not parse")?;
        if spki != key.spki()? {
            return Err("the ML-DSA-65 key is not the CA certificate's key".to_string());
        }
        Ok(Self {
            certificate: der.to_vec(),
            subject: certificate.tbs_certificate().subject().clone(),
            key,
        })
    }

    /// [`super::Authority::self_signed`] in a build with `post-quantum`.
    pub(super) fn self_signed(
        key: MlDsaKey,
        subject: &Subject,
        not_after: SystemTime,
    ) -> Result<Self, String> {
        let subject = name(subject)?;
        let profile = Profile {
            issuer: subject.clone(),
            subject: subject.clone(),
            shape: Shape::Ca,
        };
        let skew = Duration::from_secs(CLOCK_SKEW.whole_seconds().unsigned_abs());
        let certificate = build(&key, profile, &key.spki()?, skew, not_after)?;
        Ok(Self {
            certificate,
            subject,
            key,
        })
    }

    /// [`super::Authority::certificate`] in a build with `post-quantum`.
    pub(super) fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    /// [`super::Authority::issue`] in a build with `post-quantum`.
    pub(super) fn issue(&self, leaf: Leaf) -> Result<Vec<u8>, String> {
        // An ML-DSA CA certifies ML-DSA-65 keys alone (SEC-agent-plane-ml-dsa-chains §2).
        verifying_key(&leaf.key)?;
        let names = leaf
            .names
            .iter()
            .map(general_name)
            .collect::<Result<Vec<_>, _>>()?;
        let profile = Profile {
            issuer: self.subject.clone(),
            subject: name(&leaf.subject)?,
            shape: Shape::Leaf(leaf.role, names),
        };
        let most = Duration::from_secs(CLOCK_SKEW.whole_seconds().unsigned_abs());
        build(
            &self.key,
            profile,
            &leaf.key,
            leaf.skew.min(most),
            leaf.not_after,
        )
    }
}

#[cfg(feature = "issue")]
/// The certificate of the key `spki` (DER) that `profile` shapes, signed with `signer`, whose life
/// starts `skew` before now and ends at `not_after`. DER.
fn build(
    signer: &MlDsaKey,
    profile: Profile,
    spki: &[u8],
    skew: Duration,
    not_after: SystemTime,
) -> Result<Vec<u8>, String> {
    let spki =
        SubjectPublicKeyInfoOwned::from_der(spki).map_err(|_| "the public key does not parse")?;
    let not_before = SystemTime::now()
        .checked_sub(skew)
        .ok_or("the certificate's start is out of range")?;
    let time = |at: SystemTime| {
        Time::try_from(at).map_err(|e| format!("the certificate's life is out of range: {e}"))
    };
    let validity = Validity::new(time(not_before)?, time(not_after)?);
    let builder = CertificateBuilder::new(profile, serial()?, validity, spki)
        .map_err(|e| format!("cannot build the certificate: {e}"))?;
    signer
        .build(builder)?
        .to_der()
        .map_err(|e| format!("cannot encode the certificate: {e}"))
}

#[cfg(feature = "issue")]
/// The random serial every certificate this project makes gets ([`random_serial`]), drawn again
/// while its first byte is zero: a DER integer drops leading zeros, and the serial stays 16 bytes.
fn serial() -> Result<SerialNumber, String> {
    loop {
        let bytes = random_serial()?.to_bytes();
        if bytes[0] != 0 {
            return SerialNumber::new(&bytes).map_err(|e| format!("cannot encode the serial: {e}"));
        }
    }
}

#[cfg(feature = "issue")]
/// What a certificate is: a CA, or a leaf of a role with its subject alternative names.
enum Shape {
    Ca,
    Leaf(Role, Vec<GeneralName>),
}

#[cfg(feature = "issue")]
/// The extensions of a certificate of `shape`, in the order `rcgen` writes them: the subject
/// alternative names, the key usage, the extended key usage, the subject key identifier, and the
/// basic constraints.
struct Profile {
    issuer: Name,
    subject: Name,
    shape: Shape,
}

#[cfg(feature = "issue")]
impl BuilderProfile for Profile {
    fn get_issuer(&self, _subject: &Name) -> Name {
        self.issuer.clone()
    }

    fn get_subject(&self) -> Name {
        self.subject.clone()
    }

    fn build_extensions(
        &self,
        spk: SubjectPublicKeyInfoRef<'_>,
        _issuer_spk: SubjectPublicKeyInfoRef<'_>,
        tbs: &TbsCertificate,
    ) -> x509_cert::builder::Result<Vec<Extension>> {
        let subject = tbs.subject();
        let mut extensions = Vec::new();
        let is_ca = match &self.shape {
            Shape::Ca => {
                let usage = KeyUsage(KeyUsages::KeyCertSign | KeyUsages::CRLSign);
                extensions.push(usage.to_extension(subject, &extensions)?);
                true
            }
            Shape::Leaf(role, names) => {
                if !names.is_empty() {
                    let names = SubjectAltName(names.clone());
                    extensions.push(names.to_extension(subject, &extensions)?);
                }
                let usage = KeyUsage(KeyUsages::DigitalSignature.into());
                extensions.push(usage.to_extension(subject, &extensions)?);
                let purpose = match role {
                    Role::Client => ID_KP_CLIENT_AUTH,
                    Role::Server => ID_KP_SERVER_AUTH,
                };
                let purpose = ExtendedKeyUsage(vec![purpose]);
                extensions.push(purpose.to_extension(subject, &extensions)?);
                false
            }
        };
        // The first 20 bytes of the SHA-256 of the SubjectPublicKeyInfo, as `rcgen` derives it.
        let digest = Sha256::digest(spk.to_der()?);
        let identifier = SubjectKeyIdentifier(OctetString::new(&digest[..20])?);
        extensions.push(identifier.to_extension(subject, &extensions)?);
        let constraints = BasicConstraints {
            ca: is_ca,
            path_len_constraint: is_ca.then_some(0),
        };
        extensions.push(constraints.to_extension(subject, &extensions)?);
        Ok(extensions)
    }
}

/// `ring`'s system random source, as the randomness that hedges an ML-DSA signature.
struct SystemRandom;

/// The system random source failed to fill a buffer.
#[derive(Debug)]
struct Unavailable;

impl std::fmt::Display for Unavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the system random source is unavailable")
    }
}

impl std::error::Error for Unavailable {}

impl TryRng for SystemRandom {
    type Error = Unavailable;

    fn try_next_u32(&mut self) -> Result<u32, Self::Error> {
        let mut bytes = [0u8; 4];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u32::from_le_bytes(bytes))
    }

    fn try_next_u64(&mut self) -> Result<u64, Self::Error> {
        let mut bytes = [0u8; 8];
        self.try_fill_bytes(&mut bytes)?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn try_fill_bytes(&mut self, dst: &mut [u8]) -> Result<(), Self::Error> {
        ring::rand::SystemRandom::new()
            .fill(dst)
            .map_err(|_| Unavailable)
    }
}

impl TryCryptoRng for SystemRandom {}

#[cfg(test)]
mod tests {
    use std::str::FromStr as _;

    #[cfg(feature = "issue")]
    use x509_parser::prelude::{FromDer as _, X509Certificate};

    use super::*;
    use crate::ml_dsa::verifies;
    #[cfg(feature = "issue")]
    use crate::ml_dsa::Authority;
    #[cfg(feature = "issue")]
    use crate::read;

    #[cfg(feature = "issue")]
    fn x509_name(text: &str) -> Name {
        Name::from_str(text).expect("a name")
    }

    /// A subject of the common name `common_name` alone.
    fn subject_of(common_name: &str) -> Subject {
        let mut subject = Subject::new();
        subject.push_utf8("2.5.4.3", common_name);
        subject
    }

    #[cfg(feature = "issue")]
    fn in_a_day() -> SystemTime {
        SystemTime::now() + Duration::from_secs(86_400)
    }

    #[cfg(feature = "issue")]
    fn ca(common_name: &str) -> Authority {
        let key = MlDsaKey::generate().expect("key");
        Authority::self_signed(key, &subject_of(common_name), in_a_day()).expect("CA")
    }

    #[cfg(feature = "issue")]
    fn client_leaf(key: &MlDsaKey) -> Leaf {
        Leaf {
            role: Role::Client,
            subject: subject_of("edge-01"),
            names: vec![AltName::Uri("urn:opamp-fleet:host:edge-01".to_string())],
            key: key.spki().expect("spki"),
            skew: Duration::from_secs(300),
            not_after: in_a_day(),
        }
    }

    /// A CA refuses to certify a key that is no ML-DSA-65 key, and a key that is not its
    /// certificate's is not taken as its key.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(feature = "issue")]
    #[test]
    fn an_ml_dsa_ca_certifies_ml_dsa_65_keys_alone() {
        let authority = ca("Fleet ML-DSA Client CA");
        let mut leaf = client_leaf(&MlDsaKey::generate().expect("key"));
        use rcgen::PublicKeyData as _;
        leaf.key = rcgen::KeyPair::generate()
            .expect("key")
            .subject_public_key_info();
        assert!(authority.issue(leaf).is_err());
        let other = MlDsaKey::generate().expect("key");
        assert!(Authority::new(authority.certificate(), other).is_err());
    }

    /// A signature is hedged: the same message signed twice gives two signatures, and both
    /// verify.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn a_signature_is_hedged() {
        let key = MlDsaKey::generate().expect("key");
        let spki = key.spki().expect("spki");
        let first = key.sign(b"a statement").expect("sign");
        let second = key.sign(b"a statement").expect("sign");
        assert_ne!(first, second, "two signatures of one message are the same");
        verify(&spki, b"a statement", &first).expect("verifies");
        verify(&spki, b"a statement", &second).expect("verifies");
    }

    /// The seed of the key forms below, and the SPKI (DER) of the key it derives.
    fn seeded() -> (ml_dsa::Seed, Vec<u8>) {
        let seed = ml_dsa::Seed::from([7u8; 32]);
        let key = ml_dsa::SigningKey::<MlDsa65>::from_seed(&seed);
        let spki = SubjectPublicKeyInfoOwned::from_key(&key.verifying_key())
            .expect("spki")
            .to_der()
            .expect("der");
        (seed, spki)
    }

    /// The key of `seed` as PKCS#8 DER in the `seed` form, as `ml-dsa` encodes it: version 1
    /// (`v1(0)`), no attributes, no public key.
    fn seed_form_der(seed: &ml_dsa::Seed) -> Vec<u8> {
        use ml_dsa::pkcs8::EncodePrivateKey as _;
        ml_dsa::SigningKey::<MlDsa65>::from_seed(seed)
            .to_pkcs8_der()
            .expect("pkcs8")
            .as_bytes()
            .to_vec()
    }

    /// A key from its 32-byte seed is the key `ml-dsa` derives from that seed, and the key of its
    /// PKCS#8 `seed` form: the seed file `opamp-fleetctl package keygen --ml-dsa` writes keeps
    /// the key it names. What it signs verifies under its public key; a seed of another length
    /// is refused.
    /// Verifies: PKG-signatures-hybrid-ml-dsa, DEV-post-quantum-in-tls-pki
    #[test]
    fn a_key_from_its_seed_is_the_key_ml_dsa_derives() {
        let (seed, derived) = seeded();
        let key = MlDsaKey::from_seed(seed.as_slice()).expect("a key");
        assert_eq!(key.spki().expect("spki"), derived);
        let from_pkcs8 = MlDsaKey::from_pkcs8_der(&seed_form_der(&seed)).expect("pkcs8");
        assert_eq!(key.public_key(), from_pkcs8.public_key());
        let public = crate::ml_dsa::PublicKey::from_bytes(&key.public_key()).expect("public");
        let signature = key.sign(b"a statement").expect("sign");
        assert!(public.verifies(b"a statement", &signature));
        for wrong in [&[7u8; 31][..], &[7u8; 33][..], &[][..]] {
            assert_eq!(
                MlDsaKey::from_seed(wrong).expect_err("length"),
                format!("a seed is 32 bytes, not {}", wrong.len())
            );
        }
    }

    /// A v2 PKCS#8 key (RFC 5958) loads from its seed, and the `[1]` public key beside it, here
    /// another key's, is ignored.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn a_v2_key_loads_from_its_seed_and_ignores_the_public_key_beside_it() {
        let (seed, derived) = seeded();
        let v1 = seed_form_der(&seed);
        let other = MlDsaKey::generate().expect("key");
        let other_public = other.public_key();
        let mut info = ml_dsa::pkcs8::PrivateKeyInfoRef::try_from(v1.as_slice()).expect("v1");
        info.public_key =
            Some(ml_dsa::pkcs8::der::asn1::BitStringRef::from_bytes(&other_public).expect("bits"));
        let v2 = info.to_der().expect("v2");
        // A SEQUENCE with a two-byte long-form length, then the version: INTEGER 1, v2(1).
        assert_eq!(
            v2[..2],
            [0x30, 0x82],
            "the document is no long-form SEQUENCE"
        );
        assert_eq!(
            v2[4..7],
            [0x02, 0x01, 0x01],
            "the document's version is not INTEGER 1, v2(1)"
        );

        let loaded = MlDsaKey::from_pkcs8_der(&v2).expect("a v2 key loads");
        let spki = loaded.spki().expect("spki");
        assert_eq!(spki, derived, "the key is not the one its seed derives");
        assert_ne!(
            spki,
            other.spki().expect("spki"),
            "the embedded key was taken"
        );
    }

    /// A v1 PKCS#8 key with `[0]` attributes loads from its seed. `pkcs8` 0.11 encodes no
    /// attributes, so the DER is built by hand: one `friendlyName` attribute (PKCS#9) appended
    /// to the `seed` form.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn a_v1_key_with_attributes_loads_from_its_seed() {
        let (seed, derived) = seeded();
        let v1 = seed_form_der(&seed);
        assert_eq!(
            v1[..2],
            [0x30, 0x34],
            "the seed form is not 52 bytes in a SEQUENCE"
        );
        let attributes: [u8; 21] = [
            0xa0, 0x13, // [0] IMPLICIT SET OF Attribute
            0x30, 0x11, // Attribute
            0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x14, // friendlyName
            0x31, 0x04, 0x1e, 0x02, 0x00, 0x6b, // SET { BMPString "k" }
        ];
        let mut der = vec![0x30, 0x34 + 21];
        der.extend_from_slice(&v1[2..]);
        der.extend_from_slice(&attributes);

        let loaded = MlDsaKey::from_pkcs8_der(&der).expect("a key with attributes loads");
        assert_eq!(
            loaded.spki().expect("spki"),
            derived,
            "the key is not the one its seed derives"
        );
    }

    /// A self-signed certificate and a request of `P`, built with `x509-cert`.
    #[cfg(feature = "issue")]
    fn of_set<P>() -> (Vec<u8>, Vec<u8>)
    where
        P: ml_dsa::MlDsaParams
            + x509_cert::spki::AssociatedAlgorithmIdentifier<Params = x509_cert::der::AnyRef<'static>>,
    {
        let key = ml_dsa::SigningKey::<P>::from_seed(&ml_dsa::Seed::default());
        let profile = Profile {
            issuer: x509_name("CN=other"),
            subject: x509_name("CN=other"),
            shape: Shape::Ca,
        };
        let validity = Validity::from_now(Duration::from_secs(3600)).expect("validity");
        let spki = SubjectPublicKeyInfoOwned::from_key(&key.verifying_key()).expect("spki");
        let certificate =
            CertificateBuilder::new(profile, serial().expect("serial"), validity, spki)
                .expect("builder")
                .build::<_, ml_dsa::Signature<P>>(&key)
                .expect("certificate")
                .to_der()
                .expect("der");
        let request = RequestBuilder::new(x509_name("CN=other"))
            .expect("builder")
            .build::<_, ml_dsa::Signature<P>>(&key)
            .expect("request")
            .to_der()
            .expect("der");
        (certificate, request)
    }

    /// A request, a certificate and a proof of an ML-DSA-44 or ML-DSA-87 key are refused, naming
    /// the parameter set.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(feature = "issue")]
    #[test]
    fn ml_dsa_44_and_87_are_refused_naming_the_set() {
        for ((certificate, csr), set) in [
            (of_set::<ml_dsa::MlDsa44>(), "ML-DSA-44"),
            (of_set::<ml_dsa::MlDsa87>(), "ML-DSA-87"),
        ] {
            let refused = request(&csr).expect_err("request refused");
            assert!(refused.contains(set), "{refused}");
            let refused = read::certificate(&certificate).expect_err("certificate refused");
            assert!(refused.contains(set), "{refused}");
            let (_, parsed) = X509Certificate::from_der(&certificate).expect("parses");
            let refused = read::verify(parsed.public_key(), b"statement", &[0; 2420])
                .expect_err("proof refused");
            assert!(refused.contains(set), "{refused}");
            assert!(!read::Ca::of(&certificate).expect("CA").issued(&parsed));
        }
    }

    /// The verification from a SubjectPublicKeyInfo and the one from the raw key that rustls hands
    /// over agree: on a good signature, a flipped bit, another message, and a key or a signature
    /// of ML-DSA-44's or ML-DSA-87's length.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn the_two_entries_of_the_one_verification_agree() {
        let key = MlDsaKey::generate().expect("a key");
        let spki = key.spki().expect("an spki");
        let public = key.public_key();
        let signature = key.sign(b"a message").expect("a signature");
        let mut flipped = signature.clone();
        flipped[100] ^= 0x01;
        let cases: [(&[u8], &[u8], bool); 5] = [
            (b"a message", &signature, true),
            (b"a message", &flipped, false),
            (b"another message", &signature, false),
            (b"a message", &[0; 2420], false),
            (b"a message", &[0; 4627], false),
        ];
        for (message, signature, good) in cases {
            assert_eq!(verify(&spki, message, signature).is_ok(), good);
            assert_eq!(verifies(&public, message, signature), good);
        }
        for other_key in [1312, 2592] {
            assert!(!verifies(&vec![0; other_key], b"a message", &signature));
        }
    }

    /// A subject is encoded as `x509-cert` parses the same attributes: in its order, each in an
    /// RDN of its own, a country as a `PrintableString` and the rest as `UTF8String`s.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[test]
    fn a_subject_is_encoded_in_its_order_and_string_types() {
        let mut subject = Subject::new();
        subject.push_printable("2.5.4.6", "AT").expect("printable");
        subject.push_utf8("2.5.4.10", "Kunde GmbH");
        subject.push_utf8("2.5.4.3", "edge-01");
        let encoded = name(&subject).expect("a name").to_der().expect("der");
        // RFC 4514 lists the last RDN first.
        let parsed = Name::from_str("CN=edge-01,O=Kunde GmbH,C=AT")
            .expect("a name")
            .to_der()
            .expect("der");
        assert_eq!(encoded, parsed);
        let mut bad = Subject::new();
        bad.push_utf8("not an oid", "x");
        assert!(name(&bad).is_err());
    }

    /// A DNS name or a URI outside ASCII is refused with the text `x509-cert` gives it, the text
    /// `AltName::encodable` answers with in every build.
    /// Verifies: DEV-post-quantum-in-tls-pki
    #[cfg(feature = "issue")]
    #[test]
    fn a_name_outside_ascii_is_refused_with_x509_certs_text() {
        let der = x509_cert::der::asn1::Ia5String::new("urn:x:ö")
            .expect_err("refused")
            .to_string();
        for name in [
            AltName::Uri("urn:x:ö".to_string()),
            AltName::Dns("ö".to_string()),
        ] {
            assert_eq!(general_name(&name).expect_err("refused"), der);
            assert_eq!(name.encodable().expect_err("refused"), der);
        }
        let ip = general_name(&AltName::Ip("::1".parse().expect("ip"))).expect("an IP");
        assert!(matches!(ip, GeneralName::IpAddress(octets) if octets.as_bytes().len() == 16));
    }

    /// A request built on the crate's own subject reads back with its key and its SAN URIs, and one
    /// with a flipped bit in its signature, or a request of a classical key, is not taken as
    /// ML-DSA-65.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn an_ml_dsa_request_reads_back_and_a_flipped_signature_is_refused() {
        let key = MlDsaKey::generate().expect("key");
        let uris = vec![
            "urn:opamp-fleet:renewal:v1:AAAA".to_string(),
            "urn:example:other".to_string(),
        ];
        let der = build_request(&key, &subject_of("edge-01"), &uris).expect("request");
        let read = request(&der).expect("read").expect("an ML-DSA request");
        assert_eq!(read.key, key.spki().expect("spki"));
        assert_eq!(read.uris, uris);
        // The proofs are found in it as in a classical request.
        assert_eq!(
            crate::csr::requested_uri(&der, "urn:opamp-fleet:renewal:v1:"),
            Ok(Some("AAAA".to_string()))
        );
        // A bit of the challenge c̃, the signature's first bytes: the hint at its end would be
        // refused by the decoder before the verification itself runs.
        let mut flipped = der.clone();
        let challenge = flipped.len() - 3309;
        flipped[challenge] ^= 0x01;
        assert!(request(&flipped)
            .expect_err("refused")
            .contains("signature"));
        assert!(request(b"not a request").is_err());

        let classical = rcgen::KeyPair::generate().expect("key");
        let classical = rcgen::CertificateParams::new(vec!["edge".to_string()])
            .expect("params")
            .serialize_request(&classical)
            .expect("csr");
        assert_eq!(request(classical.der()), Ok(None));
    }

    /// An ML-DSA CA's client leaf is `CA:FALSE`, `digitalSignature`, `clientAuth`, carries a
    /// 16-byte positive serial and starts a little before it was signed; the CA is recognised as
    /// its issuer and an impostor CA of the same name is not. The CA itself is `CA:TRUE` with a
    /// path length of zero.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[cfg(feature = "issue")]
    #[test]
    fn an_ml_dsa_ca_issues_a_client_leaf_of_the_classical_shape() {
        use x509_parser::extensions::GeneralName as Parsed;
        let authority = ca("Fleet ML-DSA Client CA");
        let key = MlDsaKey::generate().expect("key");
        let der = authority.issue(client_leaf(&key)).expect("leaf");
        let leaf = read::certificate(&der).expect("taken");
        let constraints = leaf.basic_constraints().expect("one").expect("present");
        assert!(constraints.critical && !constraints.value.ca);
        let usage = leaf.key_usage().expect("one").expect("present").value;
        assert!(usage.digital_signature());
        assert_eq!(usage.flags, 1, "digitalSignature alone");
        let purposes = leaf
            .extended_key_usage()
            .expect("one")
            .expect("present")
            .value;
        assert!(purposes.client_auth && !purposes.server_auth && purposes.other.is_empty());
        let san = leaf
            .subject_alternative_name()
            .expect("one")
            .expect("present");
        assert!(matches!(
            san.value.general_names[..],
            [Parsed::URI("urn:opamp-fleet:host:edge-01")]
        ));
        let serial = leaf.raw_serial();
        assert_eq!(serial.len(), 16);
        assert!(serial[0] < 0x80, "positive");
        let other = authority.issue(client_leaf(&key)).expect("leaf");
        assert_ne!(
            read::certificate(&other).expect("taken").raw_serial(),
            serial
        );
        let start = leaf.validity().not_before.timestamp();
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("now")
            .as_secs();
        let early = i64::try_from(now).expect("now") - start;
        assert!((299..=360).contains(&early), "{early}");
        assert_eq!(
            leaf.public_key().raw,
            key.spki().expect("spki").as_slice(),
            "the leaf certifies the key asked for"
        );

        let ca_der = authority.certificate();
        let issuer = read::Ca::of(ca_der).expect("CA");
        assert!(issuer.issued(&leaf));
        let impostor = ca("Fleet ML-DSA Client CA");
        assert_eq!(
            read::Ca::of(impostor.certificate()).expect("CA").subject,
            issuer.subject
        );
        let forged = impostor.issue(client_leaf(&key)).expect("forged");
        assert!(!issuer.issued(&read::certificate(&forged).expect("taken")));
        // A classical CA of the same name neither issued the ML-DSA leaf nor stands in for the
        // ML-DSA CA with a leaf it signed.
        let classical_key = rcgen::KeyPair::generate().expect("key");
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).expect("params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "Fleet ML-DSA Client CA");
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Constrained(0));
        let classical_cert = params.self_signed(&classical_key).expect("classical CA");
        let classical = read::Ca::of(classical_cert.der()).expect("CA");
        assert_eq!(classical.subject, issuer.subject);
        assert!(!classical.issued(&leaf));
        let classical_issuer = rcgen::Issuer::new(params, classical_key);
        let classical_leaf = rcgen::CertificateParams::new(vec!["edge".to_string()])
            .expect("params")
            .signed_by(&rcgen::KeyPair::generate().expect("key"), &classical_issuer)
            .expect("classical leaf");
        assert!(!issuer.issued(&read::certificate(classical_leaf.der()).expect("taken")));

        let (_, ca_cert) = X509Certificate::from_der(ca_der).expect("CA");
        let constraints = ca_cert.basic_constraints().expect("one").expect("present");
        assert!(constraints.value.ca);
        assert_eq!(constraints.value.path_len_constraint, Some(0));
        let usage = ca_cert.key_usage().expect("one").expect("present").value;
        assert!(usage.key_cert_sign() && usage.crl_sign() && !usage.digital_signature());
        assert!(issuer.issued(&ca_cert), "self-signed");
    }
}
