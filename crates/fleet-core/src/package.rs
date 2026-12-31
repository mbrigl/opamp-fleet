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

/// How a download route answers the `Range` headers of a request for an artifact of `size` bytes
/// (PKG-resume-bound-counts-waits §5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ranged {
    /// `200` and the whole artifact: no range, or a form other than `bytes=<n>-`.
    Whole,
    /// `206` and the bytes from this offset on.
    From(u64),
    /// `416`: the range starts at or past the end.
    PastTheEnd,
}

/// The answer to the `Range` header values of a request, for an artifact of `size` bytes. Only one
/// value of the form `bytes=<n>-`, at most 20 digits, asks for a range; any other form, several
/// values included, asks for the whole artifact.
#[must_use]
pub fn ranged<'a>(values: impl IntoIterator<Item = &'a [u8]>, size: u64) -> Ranged {
    let mut values = values.into_iter();
    let (Some(value), None) = (values.next(), values.next()) else {
        return Ranged::Whole;
    };
    let Some(digits) = value
        .strip_prefix(b"bytes=")
        .and_then(|rest| rest.strip_suffix(b"-"))
    else {
        return Ranged::Whole;
    };
    if digits.is_empty() || digits.len() > 20 || !digits.iter().all(u8::is_ascii_digit) {
        return Ranged::Whole;
    }
    let Some(start) = std::str::from_utf8(digits)
        .ok()
        .and_then(|digits| digits.parse::<u64>().ok())
    else {
        return Ranged::Whole;
    };
    if start >= size {
        Ranged::PastTheEnd
    } else {
        Ranged::From(start)
    }
}

/// The `Content-Range` of a `206` that carries an artifact of `size` bytes from `start` on, or of
/// a `416` when `start` is `None`.
#[must_use]
pub fn content_range(start: Option<u64>, size: u64) -> String {
    match start {
        Some(start) => format!("bytes {start}-{}/{size}", size.saturating_sub(1)),
        None => format!("bytes */{size}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The range a resumed download asks with reads as the bytes from its offset on, and the
    /// `Content-Range` of a `206` and of a `416` are their fixed examples
    /// (DEV-client-server-own-repositories §16).
    /// Verifies: DEV-client-server-own-repositories, PKG-resume-bound-counts-waits
    #[test]
    fn the_range_and_the_content_range_meet_their_examples() {
        let range: &[u8] = include_bytes!("../../fleet-protocol/examples/range.txt");
        assert_eq!(ranged([range], 1000), Ranged::From(100));
        assert_eq!(
            content_range(Some(100), 1000).as_bytes(),
            include_bytes!("../../fleet-protocol/examples/content-range.txt")
        );
        assert_eq!(
            content_range(None, 1000).as_bytes(),
            include_bytes!("../../fleet-protocol/examples/content-range-past-the-end.txt")
        );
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
