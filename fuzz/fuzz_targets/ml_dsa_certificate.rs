//! A client certificate as the Server's admission and a Gateway's read it, checked against an
//! ML-DSA-65 CA (SEC-agent-plane-ml-dsa-chains §1, §10), from DER a peer chose. No input passes as
//! issued by a CA whose key it never saw; a certificate read as a CA checks its own signature.
//! Verifies: Q-2
#![no_main]

use std::str::FromStr as _;
use std::sync::OnceLock;
use std::time::{Duration, SystemTime};

use fleet_pki::ml_dsa::{Authority, MlDsaKey};
use fleet_pki::read;
use libfuzzer_sys::fuzz_target;

fn ca() -> &'static read::Ca {
    static CA: OnceLock<read::Ca> = OnceLock::new();
    CA.get_or_init(|| {
        let key = MlDsaKey::generate().expect("key");
        let name = x509_cert::name::Name::from_str("CN=Fuzz ML-DSA Client CA").expect("name");
        let not_after = SystemTime::now() + Duration::from_secs(86_400);
        let authority = Authority::self_signed(key, name, not_after).expect("CA");
        read::Ca::of(authority.certificate()).expect("CA")
    })
}

fuzz_target!(|data: &[u8]| {
    let Ok(certificate) = read::certificate(data) else {
        return;
    };
    let _ = read::id(&certificate);
    let _ = fleet_core::host::read::host(&certificate);
    assert!(
        !ca().issued(&certificate),
        "a certificate passed as issued by a key it never saw"
    );
    if let Ok(itself) = read::Ca::of(data) {
        let _ = itself.issued(&certificate);
    }
});
