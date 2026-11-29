//! What a package signature covers (PKG-signed-packages-and-delivery): not the artifact's bytes alone, but which Agent type
//! the artifact is for, at which version, and its SHA-256 — so a signed artifact cannot be offered
//! as another type's program, or under another version.
//!
//! Beside it, what a floor's signature covers (PKG-versions-high-water-mark-floor §14): an Agent type and the version
//! below which nothing of that type is taken. The two statements open with different prefixes, so
//! no package signature verifies as a floor and no floor as a package.
//!
//! Last, the one range the download routes of the Server and of a Gateway serve
//! (PKG-download-resumes-within-its-attempt §5 and §6): `Range: bytes=<n>-`.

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

/// The bytes an operator signs and a Client verifies for one floor (PKG-versions-high-water-mark-floor §14):
/// `opamp-fleet-floor-v1`, the Agent type and the version, one per line, each line ended by a
/// newline.
#[must_use]
pub fn floor_statement(agent_type: &str, version: &str) -> Vec<u8> {
    format!("opamp-fleet-floor-v1\n{agent_type}\n{version}\n").into_bytes()
}

/// How a download route answers the `Range` headers of a request for an artifact of `size` bytes
/// (PKG-download-resumes-within-its-attempt §5).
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
