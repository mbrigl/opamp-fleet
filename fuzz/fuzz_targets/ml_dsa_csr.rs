//! An ML-DSA certificate signing request as the Server reads it with `x509-cert`
//! (SEC-agent-plane-ml-dsa-chains §1, §14), from DER a peer chose. A request taken carries an
//! ML-DSA-65 key, its self-signature verified, and reads the same again. Verifies: Q-2
#![no_main]

use fleet_core::x509::ml_dsa;
use libfuzzer_sys::fuzz_target;

/// An ML-DSA-65 SubjectPublicKeyInfo: 22 bytes of header and the key's 1 952.
const SPKI_LEN: usize = 1974;

fuzz_target!(|data: &[u8]| {
    if let Ok(Some(request)) = ml_dsa::request(data) {
        assert_eq!(
            request.key.len(),
            SPKI_LEN,
            "a request of another key was taken"
        );
        assert_eq!(ml_dsa::request(data), Ok(Some(request)));
    }
});
