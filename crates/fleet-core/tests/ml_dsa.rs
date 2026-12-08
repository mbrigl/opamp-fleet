//! The ML-DSA-65 tests that need both `fleet-pki` and `fleet-core`: a request carrying this
//! project's renewal proof, a client leaf naming its host, and a renewal proof signed with
//! ML-DSA-65. They moved here from `fleet-pki` with their names and assertions unchanged, since a
//! neutral crate must not depend on `fleet-core` (DEV-nine-crates-transport-apart §26, §27).
#![cfg(feature = "post-quantum")]

use std::str::FromStr as _;
use std::time::{Duration, SystemTime};

use fleet_pki::issue::Role;
use fleet_pki::ml_dsa::{build_request, request, Authority, Leaf, MlDsaKey};
use fleet_pki::read;
use sha2::{Digest as _, Sha256};
use x509_cert::ext::pkix::name::GeneralName;
use x509_cert::name::Name;
use x509_parser::prelude::{FromDer as _, X509Certificate};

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
        fleet_pki::csr::requested_uri(&der, fleet_core::renewal::URI_PREFIX),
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
    assert_eq!(
        fleet_core::host::read::host(&leaf).as_deref(),
        Some("edge-01")
    );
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
    let statement = fleet_core::renewal::statement(&Sha256::digest(&new_key));
    let proof = fleet_core::renewal::encode(&certificate, &held.sign(&statement).expect("sign"));
    let (der, signature) = fleet_core::renewal::decode(&proof).expect("decodes");
    let parsed = read::certificate(der).expect("taken");
    read::verify(parsed.public_key(), &statement, signature).expect("holds");
    let other = MlDsaKey::generate().expect("key");
    let forged = other.sign(&statement).expect("sign");
    assert!(read::verify(parsed.public_key(), &statement, &forged).is_err());
    let another = fleet_core::renewal::statement(&Sha256::digest(b"another key"));
    assert!(read::verify(parsed.public_key(), &another, signature).is_err());
}
