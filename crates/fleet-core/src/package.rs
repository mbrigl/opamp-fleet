//! What a package signature covers (PKG-signed-packages-and-delivery): not the artifact's bytes
//! alone, but which Agent type the artifact is for, at which version, and its SHA-256 — so a signed
//! artifact cannot be offered as another type's program, or under another version.
//!
//! Beside it, what a floor's signature covers (PKG-versions-high-water-mark-floor §14): an Agent
//! type and the version below which nothing of that type is taken. The two statements open with
//! different prefixes, so no package signature verifies as a floor and no floor as a package.
//!
//! Beside both, the pair a Client holding an ML-DSA-65 key requires (SEC-post-quantum-hybrid):
//! the Ed25519 signature and the ML-DSA-65 one over the same statement, its sizes and attribute
//! here, its check in `pair`, the one place the Client, its self-update and the Server share.
//! The check stands in every build and verifies the ML-DSA-65 half through `hivevm-pki`, which
//! alone carries ML-DSA code, and only with its `post-quantum` feature
//! (SEC-post-quantum-hybrid §1, §2).
//!
//! Last, the one range the download routes of the Server and of a Gateway serve
//! (PKG-resume-bound-counts-waits §5 and §6): `Range: bytes=<n>-`.

pub mod pair;

/// The bytes an operator signs and a Client verifies for one artifact:
/// `opamp-fleet-package-v1`, the Agent type, the version and the artifact's SHA-256 in lowercase
/// hex, one per line, each line ended by a newline.
#[must_use]
pub fn statement(agent_type: &str, version: &str, content_hash: &[u8]) -> Vec<u8> {
    let mut hex = String::with_capacity(content_hash.len() * 2);
    for byte in content_hash {
        hex.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
        hex.push(char::from(b"0123456789abcdef"[usize::from(byte & 0x0f)]));
    }
    format!("opamp-fleet-package-v1\n{agent_type}\n{version}\n{hex}\n").into_bytes()
}

/// The bytes an operator signs and a Client verifies for one floor
/// (PKG-versions-high-water-mark-floor §14):
/// `opamp-fleet-floor-v1`, the Agent type and the version, one per line, each line ended by a
/// newline.
#[must_use]
pub fn floor_statement(agent_type: &str, version: &str) -> Vec<u8> {
    format!("opamp-fleet-floor-v1\n{agent_type}\n{version}\n").into_bytes()
}

/// The non-identifying attribute every Agent of a Client holding both keys reports
/// (SEC-post-quantum-hybrid §22). It only tells the Server which signature to send.
pub const SIGNATURE_ATTRIBUTE: &str = "opamp_fleet.package.signature";

/// The value of [`SIGNATURE_ATTRIBUTE`] that asks for both signatures.
pub const SIGNATURE_HYBRID: &str = "ed25519+ml-dsa-65";

/// The length of an Ed25519 signature (RFC 8032).
pub const ED25519_SIGNATURE_LEN: usize = 64;

/// The length of the pair an Agent with [`SIGNATURE_HYBRID`] is offered: the Ed25519 signature,
/// then the ML-DSA-65 one (SEC-post-quantum-hybrid §23). The sizes are fixed, so the split
/// needs no length field.
pub const PAIR_LEN: usize = ED25519_SIGNATURE_LEN + hivevm_pki::ML_DSA_65_SIGNATURE_LEN;

/// The Ed25519 and the ML-DSA-65 halves of a pair, or `None` when `pair` is not the
/// [`PAIR_LEN`] bytes of one (SEC-post-quantum-hybrid §23).
#[must_use]
pub fn split_pair(pair: &[u8]) -> Option<(&[u8], &[u8])> {
    (pair.len() == PAIR_LEN).then(|| pair.split_at(ED25519_SIGNATURE_LEN))
}

/// What the Client and the operator tool say of an encrypted archive opened without a key: the
/// setting an operator fixes, `[packages] archive_key` (PKG-signed-packages-and-delivery). Each
/// program maps its archive error to it, so the wording stands here once.
pub const ARCHIVE_KEY_REQUIRED: &str =
    "the archive is encrypted; set [packages] archive_key in supervisor.toml";

/// What both programs say of an archive the key does not open, or a damaged one.
pub const ARCHIVE_KEY_WRONG: &str =
    "cannot open the archive — [packages] archive_key is wrong, or the archive is damaged";

/// The raw ML-DSA-65 public key of its hex form, as `verification_key_ml_dsa` takes it
/// (SEC-post-quantum-hybrid §20). Every encoding of [`hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN`]
/// bytes is a key, so the length is the whole check; `pair::MlDsa65Key` decodes it.
///
/// # Errors
/// Returns what is wrong with it: not hex, or not the 1 952 bytes of an ML-DSA-65 key.
pub fn ml_dsa_public_key(text: &str) -> Result<Vec<u8>, String> {
    use hivevm_pki::ML_DSA_65_PUBLIC_KEY_LEN as PUBLIC_KEY_LEN;
    let bytes = hex::decode(text.trim()).map_err(|e| format!("not valid hex: {e}"))?;
    if bytes.len() != PUBLIC_KEY_LEN {
        return Err(format!(
            "an ML-DSA-65 public key is {PUBLIC_KEY_LEN} bytes ({} hex characters), not {}",
            PUBLIC_KEY_LEN * 2,
            bytes.len()
        ));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fixed examples of fleet-protocol (DEV-client-server-own-repositories §16).
    macro_rules! example {
        ($name:literal) => {
            include_str!(concat!("../../fleet-protocol/examples/", $name))
        };
    }

    /// The artifact the examples sign: the SHA-256 of `the artifact of the example`.
    const EXAMPLE_HASH: &str = "60f36f4a92ec51c3b36fa1e0e339009957f329c6e467be8779e6f98117140201";

    fn the_examples_statements() -> (Vec<u8>, Vec<u8>) {
        let hash = hex::decode(EXAMPLE_HASH).expect("hex");
        (
            statement("io.opentelemetry.collector", "1.2.3", &hash),
            floor_statement("io.opentelemetry.collector", "1.2.3"),
        )
    }

    /// Each statement is built as its fixed example, byte for byte.
    /// Verifies: PKG-signed-packages-and-delivery, PKG-versions-high-water-mark-floor
    #[test]
    fn each_statement_is_its_fixed_example() {
        let (package, floor) = the_examples_statements();
        assert_eq!(package, example!("package-statement.txt").as_bytes());
        assert_eq!(floor, example!("floor-statement.txt").as_bytes());
    }

    /// The fixed Ed25519 signature and the fixed pair over each statement hold; one changed byte in
    /// the statement, or in either half, refuses them, naming the half that fails.
    /// Verifies: PKG-signed-packages-and-delivery, SEC-post-quantum-hybrid
    #[test]
    fn the_fixed_signatures_hold_and_one_changed_byte_refuses_them() {
        use pair::{verify_pair, MlDsa65Key, PairRefusal};
        let ed25519_key = hex::decode(example!("ed25519-public-key.hex")).expect("hex");
        let ml_dsa_key = MlDsa65Key::from_hex(example!("ml-dsa-65-public-key.hex")).expect("key");
        let (package, floor) = the_examples_statements();
        for (statement, signature, signature_pair) in [
            (
                package,
                example!("package-signature.hex"),
                example!("package-signature-pair.hex"),
            ),
            (
                floor,
                example!("floor-signature.hex"),
                example!("floor-signature-pair.hex"),
            ),
        ] {
            let signature = hex::decode(signature).expect("hex");
            let signature_pair = hex::decode(signature_pair).expect("hex");
            assert_eq!(signature.len(), ED25519_SIGNATURE_LEN);
            assert!(hivevm_pki::read::ed25519_verifies(
                &ed25519_key,
                &statement,
                &signature
            ));
            assert_eq!(
                verify_pair(&statement, &signature_pair, &ed25519_key, &ml_dsa_key),
                Ok(())
            );

            let mut changed = statement.clone();
            changed[0] ^= 1;
            assert!(!hivevm_pki::read::ed25519_verifies(
                &ed25519_key,
                &changed,
                &signature
            ));
            assert_eq!(
                verify_pair(&changed, &signature_pair, &ed25519_key, &ml_dsa_key),
                Err(PairRefusal::Invalid {
                    ed25519: true,
                    ml_dsa_65: true
                })
            );
            let mut bad_ed25519 = signature_pair.clone();
            bad_ed25519[0] ^= 1;
            assert_eq!(
                verify_pair(&statement, &bad_ed25519, &ed25519_key, &ml_dsa_key),
                Err(PairRefusal::Invalid {
                    ed25519: true,
                    ml_dsa_65: false
                })
            );
            let mut bad_ml_dsa = signature_pair.clone();
            bad_ml_dsa[ED25519_SIGNATURE_LEN] ^= 1;
            assert_eq!(
                verify_pair(&statement, &bad_ml_dsa, &ed25519_key, &ml_dsa_key),
                Err(PairRefusal::Invalid {
                    ed25519: false,
                    ml_dsa_65: true
                })
            );
        }
    }

    /// Verifies: PKG-signed-packages-and-delivery
    #[test]
    fn the_statement_names_type_version_and_hash() {
        assert_eq!(
            statement("otelcol-contrib", "0.110.0", &[0x0a, 0xff]),
            b"opamp-fleet-package-v1\notelcol-contrib\n0.110.0\n0aff\n".to_vec()
        );
        assert_ne!(
            statement("a", "1", &[1]),
            statement("b", "1", &[1]),
            "the type is covered"
        );
        assert_ne!(
            statement("a", "1", &[1]),
            statement("a", "2", &[1]),
            "the version is covered"
        );
    }

    /// The floor statement is the prefix, the type and the version, one per line; the type and
    /// the version are covered.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn the_floor_statement_is_the_prefix_the_type_and_the_version() {
        assert_eq!(
            floor_statement("otelcol-contrib", "0.110.0"),
            b"opamp-fleet-floor-v1\notelcol-contrib\n0.110.0\n".to_vec()
        );
        assert_ne!(
            floor_statement("a", "1.0.0"),
            floor_statement("b", "1.0.0"),
            "the type is covered"
        );
        assert_ne!(
            floor_statement("a", "1.0.0"),
            floor_statement("a", "2.0.0"),
            "the version is covered"
        );
    }
}
