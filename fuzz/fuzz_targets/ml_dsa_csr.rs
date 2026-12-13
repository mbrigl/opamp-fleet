//! An ML-DSA certificate signing request as the Server reads it through `hivevm-pki`
//! (SEC-agent-plane-ml-dsa-chains §1, §14), from DER a peer chose. A request taken reads the same
//! again. Verifies: Q-2
#![no_main]

use hivevm_pki::ml_dsa;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(Some(request)) = ml_dsa::request(data) {
        assert_eq!(ml_dsa::request(data).ok(), Some(Some(request)));
    }
});
