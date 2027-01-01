//! The ML-DSA-65 test that needs both `hivevm-pki` and the contract: a renewal proof, which
//! `fleet-protocol` owns, signed with ML-DSA-65. The tests of `hivevm-pki`'s requests and CA alone
//! stay in `hivevm-pki`, since a neutral crate must not depend on this project's crates
//! (DEV-libraries-packaged-before-published §8, DEV-libraries-packaged-before-published §9).

use std::time::{Duration, SystemTime};

use hivevm_pki::issue::Role;
use hivevm_pki::ml_dsa::{AltName, Authority, Leaf, MlDsaKey, Subject};
use hivevm_pki::read;
use sha2::{Digest as _, Sha256};

/// A subject of the common name `common_name` alone.
fn subject_of(common_name: &str) -> Subject {
    let mut subject = Subject::new();
    subject.push_utf8("2.5.4.3", common_name);
    subject
}

fn in_a_day() -> SystemTime {
    SystemTime::now() + Duration::from_secs(86_400)
}

fn ca(common_name: &str) -> Authority {
    let key = MlDsaKey::generate().expect("key");
    Authority::self_signed(key, &subject_of(common_name), in_a_day()).expect("CA")
}

fn client_leaf(key: &MlDsaKey) -> Leaf {
    Leaf {
        role: Role::Client,
        subject: subject_of("edge-01"),
        names: vec![AltName::Uri(format!(
            "{}edge-01",
            fleet_protocol::host::HOST_URI_PREFIX
        ))],
        key: key.spki().expect("spki"),
        skew: Duration::from_secs(300),
        not_after: in_a_day(),
    }
}

/// A renewal proof signed with an ML-DSA-65 key over a new key holds with the key of the
/// proof's certificate, and one signed with another key does not.
/// Verifies: SEC-post-quantum-hybrid
/// Verifies: CLT-modes-and-gateway-bounds
#[test]
fn a_renewal_proof_signed_with_ml_dsa_65_holds_and_one_of_another_key_does_not() {
    let authority = ca("Fleet ML-DSA Client CA");
    let held = MlDsaKey::generate().expect("key");
    let certificate = authority.issue(client_leaf(&held)).expect("leaf");
    let new_key = MlDsaKey::generate().expect("key").spki().expect("spki");
    let statement = fleet_protocol::renewal::statement(&Sha256::digest(&new_key));
    let proof =
        fleet_protocol::renewal::encode(&certificate, &held.sign(&statement).expect("sign"));
    let (der, signature) = fleet_protocol::renewal::decode(&proof).expect("decodes");
    let parsed = read::certificate(der).expect("taken");
    read::verify(parsed.public_key(), &statement, signature).expect("holds");
    let other = MlDsaKey::generate().expect("key");
    let forged = other.sign(&statement).expect("sign");
    assert!(read::verify(parsed.public_key(), &statement, &forged).is_err());
    let another = fleet_protocol::renewal::statement(&Sha256::digest(b"another key"));
    assert!(read::verify(parsed.public_key(), &another, signature).is_err());
}
