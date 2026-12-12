//! The floors on the filesystem (PKG-versions-high-water-mark-floor §15): the default adapter behind
//! [`FloorStore`](crate::domain::floors::FloorStore).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::domain::floors::{put_into, Floor, FloorStore, Put};

/// `<data_dir>/package-floors.json`: a JSON object that maps an Agent type to its version and
/// signature, owner-only, replaced in one step and synced before the act that changed it is
/// answered.
pub struct FsFloorStore {
    path: PathBuf,
}

impl FsFloorStore {
    /// The store in the data directory `root`.
    #[must_use]
    pub fn open(root: &Path) -> Self {
        FsFloorStore {
            path: root.join(super::PACKAGE_FLOORS),
        }
    }

    fn write(&self, floors: &BTreeMap<String, Floor>) -> Result<(), String> {
        let document: BTreeMap<&String, FloorMeta> = floors
            .iter()
            .map(|(agent_type, floor)| {
                (
                    agent_type,
                    FloorMeta {
                        version: floor.version.clone(),
                        signature: hex::encode(floor.ed25519()),
                        signature_ml_dsa: floor.ml_dsa().map(hex::encode),
                    },
                )
            })
            .collect();
        let json = serde_json::to_vec_pretty(&document).expect("the floors serialize");
        super::replace_owner_only(&self.path, &json)
    }
}

/// One floor as the file holds it, the signatures in hex. The ML-DSA-65 one is written only when
/// the floor carries one (PKG-signatures-hybrid-ml-dsa §12), so a file of floors without one is
/// what the release before wrote; that release refuses a file that names it.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FloorMeta {
    version: String,
    signature: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature_ml_dsa: Option<String>,
}

impl FloorStore for FsFloorStore {
    fn load(&self) -> Result<BTreeMap<String, Floor>, String> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(e) => return Err(format!("cannot read {}: {e}", self.path.display())),
        };
        let document: BTreeMap<String, FloorMeta> = serde_json::from_slice(&bytes)
            .map_err(|e| format!("cannot parse {}: {e}", self.path.display()))?;
        document
            .into_iter()
            .map(|(agent_type, meta)| {
                let signature = hex::decode(&meta.signature).map_err(|e| {
                    format!(
                        "cannot parse {}: the signature of {agent_type:?} is not hex: {e}",
                        self.path.display()
                    )
                })?;
                // No write of any release stores another length, and its bytes would otherwise
                // read as a pair.
                if signature.len() != fleet_core::package::ED25519_SIGNATURE_LEN {
                    return Err(format!(
                        "cannot parse {}: the signature of {agent_type:?} is {} bytes, not the {} \
                         of an Ed25519 signature",
                        self.path.display(),
                        signature.len(),
                        fleet_core::package::ED25519_SIGNATURE_LEN
                    ));
                }
                let ml_dsa = meta
                    .signature_ml_dsa
                    .map(|text| {
                        let ml_dsa = hex::decode(&text).map_err(|e| e.to_string())?;
                        if ml_dsa.len() != fleet_core::package::ML_DSA_65_SIGNATURE_LEN {
                            return Err(format!(
                                "{} bytes, not the {} of an ML-DSA-65 signature",
                                ml_dsa.len(),
                                fleet_core::package::ML_DSA_65_SIGNATURE_LEN
                            ));
                        }
                        Ok(ml_dsa)
                    })
                    .transpose()
                    .map_err(|e| {
                        format!(
                            "cannot parse {}: the signature_ml_dsa of {agent_type:?}: {e}",
                            self.path.display()
                        )
                    })?;
                Ok((agent_type, Floor::of(meta.version, signature, ml_dsa)))
            })
            .collect()
    }

    fn put(&self, agent_type: &str, floor: &Floor) -> Result<Put, String> {
        let mut floors = self.load()?;
        let put = put_into(&mut floors, agent_type, floor);
        if put == Put::Stored {
            self.write(&floors)?;
        }
        Ok(put)
    }

    fn remove(&self, agent_type: &str) -> Result<bool, String> {
        let mut floors = self.load()?;
        if floors.remove(agent_type).is_none() {
            return Ok(false);
        }
        self.write(&floors)?;
        Ok(true)
    }
}
