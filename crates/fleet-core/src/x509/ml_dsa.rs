//! ML-DSA-65 keys, requests and certificates of the Agent plane, with `ml-dsa` and `x509-cert`
//! (SEC-agent-plane-ml-dsa-chains §1 to §5): only a build with `post-quantum` carries this module.
//!
//! - A key is ML-DSA-65 of FIPS 204, read from and written to PKCS#8 in the `seed` form. Its seed
//!   and its expanded key are wiped on drop, and so is every PEM or DER copy made here
//!   (SEC-secrets-wiped-client-copies-locked). A signature is the pure variant with an empty
//!   context, hedged with randomness from `ring`'s system random source.
//! - A request is read and its self-signature checked with `x509-cert`.
//! - An ML-DSA CA builds its own certificate and its leaves with `x509-cert`, in the shapes `rcgen`
//!   gives the classical ones ([`super::issue`]): the leaf of a role, the random serial, the life
//!   that starts a little before it is signed.
//! - Every verifier takes ML-DSA-65 alone. A key, a request, a certificate or a signature of
//!   ML-DSA-44 or ML-DSA-87 is refused with a message naming its parameter set.

use std::time::{Duration, SystemTime};

use ml_dsa::signature::rand_core::{TryCryptoRng, TryRng};
use ml_dsa::signature::Keypair as _;
use ml_dsa::MlDsa65;
use ring::rand::SecureRandom as _;
use sha2::{Digest as _, Sha256};
use x509_cert::builder::profile::BuilderProfile;
use x509_cert::builder::{Builder, CertificateBuilder, RequestBuilder};
use x509_cert::der::asn1::{BitString, OctetString};
use x509_cert::der::oid::db::rfc5280::{ID_KP_CLIENT_AUTH, ID_KP_SERVER_AUTH};
use x509_cert::der::oid::AssociatedOid as _;
use x509_cert::der::{Decode as _, Encode as _};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::ext::pkix::{
    BasicConstraints, ExtendedKeyUsage, KeyUsage, KeyUsages, SubjectAltName, SubjectKeyIdentifier,
};
use x509_cert::ext::{Extension, ToExtension as _};
use x509_cert::name::Name;
use x509_cert::request::{CertReq, ExtensionReq};
use x509_cert::serial_number::SerialNumber;
use x509_cert::spki::{SubjectPublicKeyInfoOwned, SubjectPublicKeyInfoRef};
use x509_cert::time::{Time, Validity};
use x509_cert::{Certificate, TbsCertificate};
use zeroize::Zeroizing;

use super::issue::{random_serial, Role, CLOCK_SKEW};

/// The dotted identifiers of RFC 9881 and the parameter set each names.
const PARAMETER_SETS: [(&str, &str); 3] = [
    ("2.16.840.1.101.3.4.3.17", "ML-DSA-44"),
    (ID_ML_DSA_65, "ML-DSA-65"),
    ("2.16.840.1.101.3.4.3.19", "ML-DSA-87"),
];

/// The one parameter set taken (SEC-agent-plane-ml-dsa-chains §1).
const ML_DSA_65: &str = "ML-DSA-65";

/// The dotted identifier of ML-DSA-65 (RFC 9881).
pub const ID_ML_DSA_65: &str = "2.16.840.1.101.3.4.3.18";

/// Whether the algorithm identifier `oid`, in dotted form, names ML-DSA-65, and nothing else: no
/// error is built for another parameter set.
#[must_use]
pub fn names_ml_dsa_65(oid: &str) -> bool {
    oid == ID_ML_DSA_65
}

/// Whether the algorithm identifier `oid`, in dotted form, names ML-DSA-65: `Ok(false)` for an
/// algorithm that is no ML-DSA at all.
///
/// # Errors
/// Returns why `what` is refused when `oid` names ML-DSA-44 or ML-DSA-87, naming the set.
pub fn is_ml_dsa_65(oid: &str, what: &str) -> Result<bool, String> {
    match PARAMETER_SETS.iter().find(|(id, _)| *id == oid) {
        None => Ok(false),
        Some((_, set)) if *set == ML_DSA_65 => Ok(true),
        Some((_, set)) => Err(format!("{what} is {set}; only {ML_DSA_65} is taken")),
    }
}

/// Whether `signature` is an ML-DSA-65 signature over `message` by the key of the
/// SubjectPublicKeyInfo `spki` (DER), in the pure variant with an empty context.
///
/// # Errors
/// Returns why it is not: a key that is no ML-DSA-65 key, ML-DSA-44's and ML-DSA-87's named, or a
/// signature that does not verify.
pub fn verify(spki: &[u8], message: &[u8], signature: &[u8]) -> Result<(), String> {
    let key = verifying_key(spki)?;
    let verified = ml_dsa::Signature::<MlDsa65>::try_from(signature)
        .is_ok_and(|signature| key.verify_with_context(message, b"", &signature));
    if verified {
        Ok(())
    } else {
        Err("the ML-DSA-65 signature does not verify".to_string())
    }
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

/// An ML-DSA-65 signing key. Its seed and its expanded key are wiped when it is dropped:
/// `ml-dsa` is built with `zeroize` (SEC-secrets-wiped-client-copies-locked).
pub struct MlDsaKey(Box<ml_dsa::SigningKey<MlDsa65>>);

/// The key is a secret, so a `Debug` never prints it.
impl std::fmt::Debug for MlDsaKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MlDsaKey").finish_non_exhaustive()
    }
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
        ml_dsa::SigningKey::<MlDsa65>::try_from(info)
            .map(|key| Self(Box::new(key)))
            .map_err(|_| "the ML-DSA-65 key is not in the PKCS#8 seed form".to_string())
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

/// What an ML-DSA-65 request asks for, its self-signature verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// The key it asks to be certified, as a SubjectPublicKeyInfo (DER).
    pub key: Vec<u8>,
    /// The SAN URIs it asks for, in their order.
    pub uris: Vec<String>,
}

/// The ML-DSA request `der`, its self-signature verified with ML-DSA-65, or `Ok(None)` for a
/// request whose key is no ML-DSA key at all, which is the classical reader's.
///
/// # Errors
/// Returns why the request is refused:
/// - it does not parse, or is not in the one DER encoding its content has;
/// - its key or its signature algorithm is ML-DSA-44 or ML-DSA-87, naming the set;
/// - its signature algorithm is not ML-DSA-65 with absent parameters, or its signature does not
///   verify.
pub fn request(der: &[u8]) -> Result<Option<Request>, String> {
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

/// A request for `key` naming `subject` and asking for the SAN URIs `uris`, signed with `key`:
/// what a Client sends to move to ML-DSA (SEC-agent-plane-ml-dsa-chains §13). DER.
///
/// # Errors
/// Returns an error when a URI is no IA5 string, or the request cannot be encoded or signed.
pub fn build_request(key: &MlDsaKey, subject: Name, uris: &[String]) -> Result<Vec<u8>, String> {
    let mut builder =
        RequestBuilder::new(subject).map_err(|e| format!("cannot build the request: {e}"))?;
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

/// A leaf an ML-DSA CA issues.
pub struct Leaf {
    /// What it is for.
    pub role: Role,
    /// Its subject.
    pub subject: Name,
    /// Its subject alternative names, none for no extension.
    pub names: Vec<GeneralName>,
    /// The key it certifies, an ML-DSA-65 SubjectPublicKeyInfo (DER).
    pub key: Vec<u8>,
    /// How far its life starts before it is signed; more than [`CLOCK_SKEW`] is taken as
    /// [`CLOCK_SKEW`].
    pub skew: Duration,
    /// When its life ends.
    pub not_after: SystemTime,
}

/// An ML-DSA-65 CA: its certificate and its key.
pub struct Authority {
    certificate: Vec<u8>,
    subject: Name,
    key: MlDsaKey,
}

impl Authority {
    /// The CA of the certificate `der` and its key `key`.
    ///
    /// # Errors
    /// Returns an error when `der` is no certificate or `key` is not its key.
    pub fn new(der: &[u8], key: MlDsaKey) -> Result<Self, String> {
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

    /// A self-signed CA of `key` named `subject`, whose life starts [`CLOCK_SKEW`] before it is
    /// signed and ends at `not_after`: `CA:TRUE` with a path length of zero, `keyCertSign` and
    /// `cRLSign`, as the operator program makes a classical CA (SEC-agent-plane-ml-dsa-chains §2).
    ///
    /// # Errors
    /// Returns an error when the system has no secure random source or the certificate cannot be
    /// built.
    pub fn self_signed(
        key: MlDsaKey,
        subject: Name,
        not_after: SystemTime,
    ) -> Result<Self, String> {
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

    /// The CA's certificate, DER.
    #[must_use]
    pub fn certificate(&self) -> &[u8] {
        &self.certificate
    }

    /// The certificate of `leaf`, signed by this CA, DER: `CA:FALSE`, `digitalSignature` alone,
    /// the extended key usage of its role alone, and a random serial of its own.
    ///
    /// # Errors
    /// Returns an error when the leaf's key is no ML-DSA-65 key, ML-DSA-44's and ML-DSA-87's
    /// named, the system has no secure random source, or the certificate cannot be built.
    pub fn issue(&self, leaf: Leaf) -> Result<Vec<u8>, String> {
        // An ML-DSA CA certifies ML-DSA-65 keys alone (SEC-agent-plane-ml-dsa-chains §2).
        verifying_key(&leaf.key)?;
        let profile = Profile {
            issuer: self.subject.clone(),
            subject: leaf.subject,
            shape: Shape::Leaf(leaf.role, leaf.names),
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

/// What a certificate is: a CA, or a leaf of a role with its subject alternative names.
enum Shape {
    Ca,
    Leaf(Role, Vec<GeneralName>),
}

/// The extensions of a certificate of `shape`, in the order `rcgen` writes them: the subject
/// alternative names, the key usage, the extended key usage, the subject key identifier, and the
/// basic constraints.
struct Profile {
    issuer: Name,
    subject: Name,
    shape: Shape,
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

    use x509_parser::prelude::{FromDer as _, X509Certificate};

    use super::*;
    use crate::x509::read;

    fn name(text: &str) -> Name {
        Name::from_str(text).expect("a name")
    }

    fn in_a_day() -> SystemTime {
        SystemTime::now() + Duration::from_secs(86_400)
    }

    fn ca(common_name: &str) -> Authority {
        let key = MlDsaKey::generate().expect("key");
        Authority::self_signed(key, name(&format!("CN={common_name}")), in_a_day()).expect("CA")
    }

    fn client_leaf(key: &MlDsaKey) -> Leaf {
        Leaf {
            role: Role::Client,
            subject: name("CN=edge-01,O=Customer"),
            names: vec![GeneralName::UniformResourceIdentifier(
                x509_cert::der::asn1::Ia5String::new("urn:opamp-fleet:host:edge-01").expect("uri"),
            )],
            key: key.spki().expect("spki"),
            skew: Duration::from_secs(300),
            not_after: in_a_day(),
        }
    }

    /// A request built with `x509-cert` reads back with its key and its SAN URIs, and one with a
    /// flipped bit in its signature, or a request of a classical key, is not taken as ML-DSA-65.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    #[test]
    fn an_ml_dsa_request_reads_back_and_a_flipped_signature_is_refused() {
        let key = MlDsaKey::generate().expect("key");
        let uris = vec![
            "urn:opamp-fleet:renewal:v1:AAAA".to_string(),
            "urn:example:other".to_string(),
        ];
        let der = build_request(&key, name("CN=edge-01"), &uris).expect("request");
        let read = request(&der).expect("read").expect("an ML-DSA request");
        assert_eq!(read.key, key.spki().expect("spki"));
        assert_eq!(read.uris, uris);
        // The proofs are found in it as in a classical request.
        assert_eq!(
            crate::csr::requested_uri(&der, crate::renewal::URI_PREFIX),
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
        assert_eq!(read::host(&leaf).as_deref(), Some("edge-01"));
        let san = leaf
            .subject_alternative_name()
            .expect("one")
            .expect("present");
        assert!(matches!(san.value.general_names[..], [Parsed::URI(_)]));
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

    /// A CA refuses to certify a key that is no ML-DSA-65 key, and a key that is not its
    /// certificate's is not taken as its key.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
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

    /// A renewal proof signed with an ML-DSA-65 key over a new key holds with the key of the
    /// proof's certificate, and one signed with another key does not.
    /// Verifies: SEC-agent-plane-ml-dsa-chains
    /// Verifies: CLT-modes-and-gateway
    #[test]
    fn a_renewal_proof_signed_with_ml_dsa_65_holds_and_one_of_another_key_does_not() {
        let authority = ca("Fleet ML-DSA Client CA");
        let held = MlDsaKey::generate().expect("key");
        let certificate = authority.issue(client_leaf(&held)).expect("leaf");
        let new_key = MlDsaKey::generate().expect("key").spki().expect("spki");
        let statement = crate::renewal::statement(&Sha256::digest(&new_key));
        let proof = crate::renewal::encode(&certificate, &held.sign(&statement).expect("sign"));
        let (der, signature) = crate::renewal::decode(&proof).expect("decodes");
        let parsed = read::certificate(der).expect("taken");
        read::verify(parsed.public_key(), &statement, signature).expect("holds");
        let other = MlDsaKey::generate().expect("key");
        let forged = other.sign(&statement).expect("sign");
        assert!(read::verify(parsed.public_key(), &statement, &forged).is_err());
        let another = crate::renewal::statement(&Sha256::digest(b"another key"));
        assert!(read::verify(parsed.public_key(), &another, signature).is_err());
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

    /// A self-signed certificate and a request of `P`, built with `x509-cert`.
    fn of_set<P>() -> (Vec<u8>, Vec<u8>)
    where
        P: ml_dsa::MlDsaParams
            + x509_cert::spki::AssociatedAlgorithmIdentifier<Params = x509_cert::der::AnyRef<'static>>,
    {
        let key = ml_dsa::SigningKey::<P>::from_seed(&ml_dsa::Seed::default());
        let profile = Profile {
            issuer: name("CN=other"),
            subject: name("CN=other"),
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
        let request = RequestBuilder::new(name("CN=other"))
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
}
