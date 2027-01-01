//! Structural: reads the sources that use the PKCS#11 primitives.
//!
//! The PKCS#11 primitives are written once, in `hivevm_pki::pkcs11`
//! (DEV-libraries-packaged-before-published §4), and DEV-libraries-packaged-before-published §5 has
//! a
//! measurement that finds one written twice move it under
//! DEV-libraries-packaged-before-published §3.
//! The Server's token adapter, the operator program's, and the operator program's test token all
//! use it, and none restates the curve, the error text, the module's context and its
//! initialisation, the slot lookup, the user's login, the point or the signature's DER. The test
//! reads source text without its comments, as the dependency-direction test reads source.

use std::fs;
use std::path::Path;

/// The files that reach a token, by their path from the workspace's `crates` directory.
const USERS: &[&str] = &[
    "fleet-server/src/trust/pkcs11.rs",
    "fleet-tools/src/token.rs",
    "fleet-tools/src/pki.rs",
];

/// What `hivevm_pki::pkcs11` defines or does and a user of a token must not write again.
const RESTATED: &[&str] = &[
    "P256_PARAMS: &[u8]",
    "fn text(",
    "fn contexts(",
    "fn context(",
    "fn slot_of(",
    "fn log_in(",
    "fn ec_point(",
    "fn der_signature(",
    "Pkcs11::new(",
    ".initialize(",
    "get_slots_with_token(",
    "UserType::User",
];

/// `source` without its comments: a line that is one, and what follows ` //` on a line. None of the
/// files read holds `//` inside a string.
fn code(source: &str) -> String {
    source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .map(|line| line.split(" //").next().unwrap_or(line))
        .collect::<Vec<_>>()
        .join("\n")
}

/// DEV-libraries-packaged-before-published §3, DEV-libraries-packaged-before-published §5: one
/// PKCS#11
/// adapter, which every
/// token user calls.
/// Verifies: DEV-libraries-packaged-before-published
#[test]
fn every_user_of_a_token_calls_the_primitives_of_the_core_and_restates_none() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for user in USERS {
        let source = code(&fs::read_to_string(crates.join(user)).expect(user));
        assert!(
            source.contains("hivevm_pki::pkcs11::"),
            "{user} does not call hivevm_pki::pkcs11"
        );
        for restated in RESTATED {
            assert!(
                !source.contains(restated),
                "{user} restates {restated:?}, which hivevm_pki::pkcs11 holds"
            );
        }
    }
}
