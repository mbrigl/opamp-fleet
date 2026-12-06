//! A renewal proof (CLT-modes-and-gateway §18) whose certificate's key may be ML-DSA-65
//! (SEC-agent-plane-ml-dsa-chains §14), checked as the Server checks it, from bytes a peer chose.
//! A proof that holds for one new key does not hold for another. Verifies: Q-2
#![no_main]

use fleet_core::renewal;
use fleet_core::x509::read;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((der, signature)) = renewal::decode(data) else {
        return;
    };
    let Ok(certificate) = read::certificate(der) else {
        return;
    };
    let statement = renewal::statement(&[0; 32]);
    if read::verify(certificate.public_key(), &statement, signature).is_ok() {
        let other = renewal::statement(&[1; 32]);
        assert!(read::verify(certificate.public_key(), &other, signature).is_err());
    }
});
