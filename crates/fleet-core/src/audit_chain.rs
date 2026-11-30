//! The link of an audit record's hash chain, which the Server's record and the Client's share
//! (SEC-append-only-audit-record, SEC-client-audit-record-chained): each entry names the SHA-256 of
//! the line before it as written, and the first entry of a chain names 64 zeros.

use sha2::{Digest, Sha256};

/// The `prev` of the first entry of a chain: no line comes before it.
pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// The SHA-256 of a line as written, its newline left out, in lowercase hex: the `prev` of the
/// entry after it.
#[must_use]
pub fn line_hash(line: &[u8]) -> String {
    hex::encode(Sha256::digest(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The genesis is as long as a hash, and a line hashes to the SHA-256 of its bytes.
    /// Verifies: SEC-client-audit-record-chained
    #[test]
    fn a_line_hashes_to_its_sha256_and_the_genesis_is_as_long() {
        assert_eq!(GENESIS.len(), line_hash(b"").len());
        assert_eq!(
            line_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
