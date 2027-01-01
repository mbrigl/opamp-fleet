//! The form of an enrolment token: `ofe1.<id>.<secret>`, its id and its secret base64url without
//! padding.
//!
//! The Server writes a token with [`write`] when it issues one. A Client reads one from its token
//! file, and the Server from a request's `Authorization`, by [`parts`]. That is all both ends
//! check alike: a Client takes a token with an empty part, and the Server goes on to check the
//! lengths of the id and the secret it issued.

// SEC-enrolment-bootstrap-or-token §10 and §11 (DEV-libraries-packaged-before-published §12). A
// token
// is a secret, so the one written stands in a buffer wiped when it is dropped
// (SEC-client-secrets-kept-close).

use zeroize::Zeroizing;

/// What every token starts with: its format's name and version.
pub const PREFIX: &str = "ofe1";

/// The token of `id` and `secret`, in a buffer wiped when it is dropped.
#[must_use]
pub fn write(id: &str, secret: &str) -> Zeroizing<String> {
    Zeroizing::new(format!("{PREFIX}.{id}.{secret}"))
}

/// The id and the secret of `token`, when it is [`PREFIX`] and two more parts, separated by `.`;
/// `None` for any other number of parts or another first one. A part may be empty.
#[must_use]
pub fn parts(token: &str) -> Option<(&str, &str)> {
    let mut parts = token.split('.');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(PREFIX), Some(id), Some(secret), None) => Some((id, secret)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../examples/enrolment-token.txt");
    const ID: &str = "ZXhhbXBsZSBpZCEh";
    const SECRET: &str = "YSBzZWNyZXQgbWFkZSBmb3IgdGhlIGV4YW1wbGUuLi4";

    /// A token writes its example, and the example reads as its id and its secret.
    /// Verifies: DEV-libraries-packaged-before-published, SEC-enrolment-bootstrap-or-token
    #[test]
    fn a_token_writes_and_reads_its_example() {
        assert_eq!(write(ID, SECRET).as_str(), EXAMPLE);
        assert_eq!(parts(EXAMPLE), Some((ID, SECRET)));
    }

    /// Another prefix and another number of parts are no token; an empty part is.
    /// Verifies: SEC-enrolment-bootstrap-or-token
    #[test]
    fn another_prefix_or_number_of_parts_is_no_token() {
        for other in [
            "ofe2.aWQ.c2VjcmV0",
            "OFE1.aWQ.c2VjcmV0",
            "ofe1.aWQ",
            "ofe1.aWQ.c2VjcmV0.x",
            "ofe1",
            "",
            "aWQ.c2VjcmV0",
        ] {
            assert_eq!(parts(other), None, "{other}");
        }
        assert_eq!(parts("ofe1.."), Some(("", "")));
    }
}
