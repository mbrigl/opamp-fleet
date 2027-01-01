//! The signing file: what a Package's signatures cover, carried from the bundled UI to the machine
//! that holds the key, and the signatures carried back.
//!
//! [`FORMAT_V1`] carries the Ed25519 signature of each entry, [`FORMAT_V2`] the ML-DSA-65
//! signature beside it, as `signature_ml_dsa`. A reader refuses another format and a field it does
//! not know, at the top or in an entry, rather than guess at it: a later format is a new value,
//! never an edit of one. What else a file must be to be signed or imported is the reader's.

// PKG-signed-packages-and-delivery §20, SEC-post-quantum-hybrid §28. The file is one an operator
// keeps and carries, no body an end serves, so it is read strictly
// (DEV-libraries-packaged-before-published §15).

use serde::{Deserialize, Serialize};

/// The format the bundled UI writes and the Ed25519 key alone signs.
pub const FORMAT_V1: &str = "opamp-fleet-signing-v1";

/// The format of a file signed with both keys: [`FORMAT_V1`] with `signature_ml_dsa` beside
/// `signature` in each entry.
pub const FORMAT_V2: &str = "opamp-fleet-signing-v2";

/// The fields of a file, in the order [`write`] writes them.
pub const FIELDS: &[&str] = &["format", "agent_type", "version", "entries"];

/// The fields of an entry, in the order [`write`] writes them. `signature_ml_dsa` belongs to a
/// [`FORMAT_V2`] file alone.
pub const ENTRY_FIELDS: &[&str] = &["os", "arch", "sha256", "signature", "signature_ml_dsa"];

/// One Package's signing file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SigningFile {
    /// [`FORMAT_V1`] or [`FORMAT_V2`].
    pub format: String,
    pub agent_type: String,
    pub version: String,
    pub entries: Vec<Entry>,
}

/// One platform's entry: what the Package holds for it, and once signed, the signatures, in hex.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub os: String,
    pub arch: String,
    /// The entry's `content_hash`, 64 lowercase hex characters.
    pub sha256: String,
    /// The Ed25519 signature, absent in a file not yet signed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
    /// The ML-DSA-65 signature of a [`FORMAT_V2`] file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature_ml_dsa: Option<String>,
}

/// Why a text is no signing file, or a file cannot be written.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The text is no JSON of a signing file's shape, or holds a field it does not know.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// Reads a signing file from `text`, refusing a field it does not know.
///
/// # Errors
/// [`Error::Json`] when the text is no signing file's shape.
pub fn read(text: &str) -> Result<SigningFile, Error> {
    Ok(serde_json::from_str(text)?)
}

/// Writes `file` as `opamp-fleetctl` writes it: indented by two spaces, its fields in the order of
/// [`FIELDS`] and [`ENTRY_FIELDS`], and a newline at the end.
///
/// # Errors
/// [`Error::Json`] when the file cannot be written.
pub fn write(file: &SigningFile) -> Result<String, Error> {
    let mut text = serde_json::to_string_pretty(file)?;
    text.push('\n');
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: &str = include_str!("../examples/signing-file-v1.json");
    const V2: &str = include_str!("../examples/signing-file-v2.json");

    /// Each fixed example reads as its format and writes back byte for byte.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn each_example_reads_as_its_format_and_writes_back_byte_for_byte() {
        for (example, format, ml_dsa) in [(V1, FORMAT_V1, false), (V2, FORMAT_V2, true)] {
            let file = read(example).expect("the example reads");
            assert_eq!(file.format, format);
            assert_eq!(
                file.entries[0].signature_ml_dsa.is_some(),
                ml_dsa,
                "{format}"
            );
            assert_eq!(write(&file).expect("write"), example, "{format}");
        }
    }

    /// A field this format does not know, at the top or in an entry, is refused.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn a_field_it_does_not_know_is_refused_at_the_top_and_in_an_entry() {
        let mut top: serde_json::Value = serde_json::from_str(V1).expect("json");
        top["deployment"] = "edge".into();
        let mut entry: serde_json::Value = serde_json::from_str(V1).expect("json");
        entry["entries"][0]["size"] = 7.into();
        for (case, body) in [("top", top), ("entry", entry)] {
            let error = read(&body.to_string()).expect_err(case).to_string();
            assert!(error.contains("unknown field"), "{case}: {error}");
        }
    }

    /// [`FIELDS`] and [`ENTRY_FIELDS`] are the fields [`write`] writes, in its order, so the
    /// formats a page states against them are the ones a file holds.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn the_fields_are_the_ones_written_in_their_order() {
        let text = write(&read(V2).expect("read")).expect("write");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        for (fields, object, indent) in [
            (FIELDS, &value, "\n  "),
            (ENTRY_FIELDS, &value["entries"][0], "\n      "),
        ] {
            let mut named: Vec<&str> = fields.to_vec();
            named.sort_unstable();
            let written: Vec<&str> = object
                .as_object()
                .expect("an object")
                .keys()
                .map(String::as_str)
                .collect();
            assert_eq!(written, named, "the fields are the ones written");
            let at: Vec<usize> = fields
                .iter()
                .map(|field| text.find(&format!("{indent}\"{field}\":")).expect(field))
                .collect();
            assert!(at.is_sorted(), "{fields:?} in the order written: {at:?}");
        }
    }
}
