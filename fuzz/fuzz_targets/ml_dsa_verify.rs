//! The ML-DSA-65 verification of `hivevm_pki`, which `hivevm_tls`'s verification algorithm takes
//! (SEC-agent-plane-ml-dsa-chains §1, §3), over the public key, the message and the signature a
//! peer chose: a certificate's and a CertificateVerify's. The input is a public key's 1 952
//! bytes, a signature's 3 309 and the message; a shorter input is a shorter key or signature,
//! which never verifies. A signature that verifies does not verify for another message.
//! Verifies: Q-2
#![no_main]

use hivevm_pki::ml_dsa::verifies;
use hivevm_tls::ml_dsa::{PUBLIC_KEY_LEN, SIGNATURE_LEN};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let (public_key, rest) = data.split_at(data.len().min(PUBLIC_KEY_LEN));
    let (signature, message) = rest.split_at(rest.len().min(SIGNATURE_LEN));
    let verified = verifies(public_key, message, signature);
    if public_key.len() < PUBLIC_KEY_LEN || signature.len() < SIGNATURE_LEN {
        assert!(!verified, "a key or a signature of another length verified");
    }
    if verified {
        let mut other = message.to_vec();
        other.push(0);
        assert!(!verifies(public_key, &other, signature));
    }
});
