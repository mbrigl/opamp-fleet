//! The package floors as a Server serves them to its members: the floor of each Agent type, its
//! version and the operator's signatures over its floor statement, in hex.
//!
//! [`PATH`] serves each floor with its Ed25519 signature, [`PATH_ML_DSA`] each floor that carries
//! an ML-DSA-65 signature too, with both. A body is a JSON object that maps an Agent type to its
//! floor, its keys in the order of the alphabet. A reader ignores a field it does not know, so a
//! Client reads the floors of a later Server.

// PKG-versions-high-water-mark-floor §15 and §16, SEC-post-quantum-hybrid §24 and §27; the
// served body is no file an end keeps, so the Client's kept floors stay a type of its own
// (DEV-libraries-packaged-before-published §15).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Where a member fetches the floor of each Agent type, from its Server or its Gateway.
pub const PATH: &str = "/v1/package-floors";

/// Where a member that holds both package keys fetches the floors that carry both signatures.
pub const PATH_ML_DSA: &str = "/v1/package-floors/ml-dsa-65";

/// One floor as [`PATH`] serves it: the operator's Ed25519 signature over its floor statement in
/// hex, and the version.
// The fields stand in the order of the alphabet, as the body's keys do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Floor {
    pub signature: String,
    pub version: String,
}

/// Floors by Agent type, as [`PATH`] serves them.
pub type Floors = BTreeMap<String, Floor>;

/// One floor as [`PATH_ML_DSA`] serves it: the operator's Ed25519 and ML-DSA-65 signatures over
/// its floor statement, each in hex, and the version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FloorPair {
    pub signature: String,
    pub signature_ml_dsa: String,
    pub version: String,
}

/// Floors with both signatures by Agent type, as [`PATH_ML_DSA`] serves them.
pub type FloorPairs = BTreeMap<String, FloorPair>;

/// Why a body is no body of floors.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Not a JSON object that maps an Agent type to a floor: a field missing, or of another type.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// The floors a body of [`PATH`] names. A field a floor does not know is ignored.
///
/// # Errors
/// [`Error::Json`] for a body that is not a JSON object that maps an Agent type to a version and
/// a signature.
pub fn read(body: &[u8]) -> Result<Floors, Error> {
    Ok(serde_json::from_slice(body)?)
}

/// The floors a body of [`PATH_ML_DSA`] names. A field a floor does not know is ignored.
///
/// # Errors
/// [`Error::Json`] for a body that is not a JSON object that maps an Agent type to a version and
/// the two signatures.
pub fn read_pairs(body: &[u8]) -> Result<FloorPairs, Error> {
    Ok(serde_json::from_slice(body)?)
}

/// The body of [`PATH`] that serves `floors`.
#[must_use]
pub fn write(floors: &Floors) -> String {
    // A map of strings to structs of strings always serializes.
    serde_json::to_string(floors).expect("floors serialize")
}

/// The body of [`PATH_ML_DSA`] that serves `floors`.
#[must_use]
pub fn write_pairs(floors: &FloorPairs) -> String {
    serde_json::to_string(floors).expect("floors serialize")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOORS: &[u8] = include_bytes!("../examples/floors.json");
    const FLOOR_PAIRS: &[u8] = include_bytes!("../examples/floor-pairs.json");
    const LATER: &[u8] = include_bytes!("../examples/floors-of-a-later-release.json");

    fn floors() -> Floors {
        [("otelcol", "07", "2.0.0"), ("promtail", "08", "3.0.0")]
            .into_iter()
            .map(|(agent_type, byte, version)| {
                (
                    agent_type.to_owned(),
                    Floor {
                        signature: byte.repeat(64),
                        version: version.to_owned(),
                    },
                )
            })
            .collect()
    }

    /// The example of [`PATH`] reads as its floors, and those floors write the example byte for
    /// byte.
    /// Verifies: DEV-libraries-packaged-before-published, PKG-versions-high-water-mark-floor
    #[test]
    fn the_floors_read_and_write_their_example() {
        assert_eq!(read(FLOORS).expect("the example reads"), floors());
        assert_eq!(write(&floors()).as_bytes(), FLOORS);
    }

    /// The example of [`PATH_ML_DSA`] reads as its floors, and those floors write the example byte
    /// for byte.
    /// Verifies: DEV-libraries-packaged-before-published, SEC-post-quantum-hybrid
    #[test]
    fn the_floor_pairs_read_and_write_their_example() {
        let pairs: FloorPairs = [(
            "otelcol".to_owned(),
            FloorPair {
                signature: "07".repeat(64),
                signature_ml_dsa: "05".repeat(3309),
                version: "2.0.0".to_owned(),
            },
        )]
        .into();
        assert_eq!(read_pairs(FLOOR_PAIRS).expect("the example reads"), pairs);
        assert_eq!(write_pairs(&pairs).as_bytes(), FLOOR_PAIRS);
    }

    /// The floors of a later release, with a field this one does not know, read as the floors
    /// they name, on both paths.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn a_field_of_a_later_release_is_ignored() {
        assert_eq!(read(LATER).expect("the later floors read"), floors());
        let later_pair = br#"{"otelcol":{"published":"2027-01-04","signature":"07","signature_ml_dsa":"05","version":"2.0.0"}}"#;
        assert_eq!(read_pairs(later_pair).expect("read").len(), 1);
    }

    /// A floor with a field missing, or of another type, is no body of floors.
    /// Verifies: DEV-libraries-packaged-before-published
    #[test]
    fn a_field_missing_or_of_another_type_is_refused() {
        for body in [
            &br#"{"otelcol":{"version":"2.0.0"}}"#[..],
            br#"{"otelcol":{"signature":"07","version":2}}"#,
            br#"["otelcol"]"#,
        ] {
            assert!(read(body).is_err(), "{}", String::from_utf8_lossy(body));
        }
        assert!(read_pairs(br#"{"otelcol":{"signature":"07","version":"2.0.0"}}"#).is_err());
    }
}
