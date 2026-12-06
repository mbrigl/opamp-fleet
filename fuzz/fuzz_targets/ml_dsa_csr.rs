//! An ML-DSA certificate signing request as the Server reads it with `x509-cert`
//! (SEC-agent-plane-ml-dsa-chains §1, §14), from DER a peer chose. A request taken reads the same
//! again. Verifies: Q-2
#![no_main]

use fleet_core::x509::ml_dsa;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(Some(request)) = ml_dsa::request(data) {
        assert_eq!(ml_dsa::request(data), Ok(Some(request)));
    }
});
