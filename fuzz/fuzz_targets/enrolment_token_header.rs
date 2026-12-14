//! The `Authorization` value of a request on the enrolment listener, read before anything else of
//! it (SEC-enrolment-bootstrap-or-token §12): the one part of a request head from a peer without a
//! certificate that the Server parses. Verifies: Q-2, SEC-enrolment-bootstrap-or-token
#![no_main]

use std::sync::{Arc, OnceLock};

use fleet_server::trust::enrolment_token::EnrolmentTokenStore as _;
use fleet_server::trust::enrolment_token::{EnrolmentTokens, Token, MAX_HEADER_BYTES};
use libfuzzer_sys::fuzz_target;

/// The id of the one token on record: 12 zero bytes. Its secret is 32 zero bytes, so the seed
/// `Bearer ofe1.AAAAAAAAAAAAAAAA.<43 × A>` admits and the fuzzer reaches past the hash compare.
const ID: &str = "AAAAAAAAAAAAAAAA";

/// The SHA-256 of 32 zero bytes.
const ZERO_SECRET_SHA256: &str = "66687aadf862bd776c8fc18b8e9f8e20089714856ee233b3902a591d0d5f2925";

fn tokens() -> &'static EnrolmentTokens {
    static TOKENS: OnceLock<(tempfile::TempDir, EnrolmentTokens)> = OnceLock::new();
    &TOKENS
        .get_or_init(|| {
            let dir = tempfile::tempdir().expect("tempdir");
            let store = fleet_server::stores::fs::FsEnrolmentTokenStore::open(dir.path());
            store
                .insert(&Token {
                    id: ID.to_string(),
                    secret_sha256: ZERO_SECRET_SHA256.to_string(),
                    subject: fleet_server::trust::revocation::SubjectValues {
                        organization: "Fuzz".to_string(),
                        organizational_unit: "Header".to_string(),
                        ..Default::default()
                    },
                    issued_ms: 0,
                    not_after_ms: u64::MAX,
                    max_hosts: 1,
                    filed: Vec::new(),
                })
                .expect("the token");
            let tokens = EnrolmentTokens::open_on(
                Arc::new(fleet_server::clock::SystemClock),
                Arc::new(fleet_server::trust::token_secrets::SystemSecrets),
                Box::new(store),
            )
            .expect("tokens");
            (dir, tokens)
        })
        .1
}

fuzz_target!(|data: &[u8]| {
    if let Some(admitted) = tokens().admit(Some(data)).expect("the record reads") {
        assert!(
            data.len() <= MAX_HEADER_BYTES,
            "a value over the bound was read"
        );
        assert_eq!(admitted.id, ID);
    }
});
