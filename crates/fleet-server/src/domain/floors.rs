//! The floors the operator signed (PKG-versions-high-water-mark-floor): one per Agent type, the
//! version below which no Client takes a package of that type. The Server stores them, serves them
//! to every member on the Agent plane, and checks their signatures only to say what it found — the
//! Client's check decides (PKG-versions-high-water-mark-floor §15).
//!
//! A floor is raised, or removed and set anew: a write below the one stored is refused. The Server
//! cannot sign a floor, so a Server that is compromised can withhold one but never lower what a
//! Client has kept (PKG-versions-high-water-mark-floor §20).

use std::collections::BTreeMap;
use std::sync::Mutex;

use hivevm_pki::ML_DSA_65_SIGNATURE_LEN;

use crate::domain::packages::{
    PackageId, SignatureState, SignatureVerifier, ED25519_SIGNATURE_LEN,
};

/// One stored floor: the version and the operator's signature over its statement
/// (`fleet_protocol::package::floor_statement`, PKG-versions-high-water-mark-floor §14).
///
/// `signature` is the Ed25519 signature alone, 64 bytes, or the pair a Client with both keys
/// checks, Ed25519 then ML-DSA-65, [`PAIR_LEN`](fleet_protocol::package::PAIR_LEN) bytes
/// (SEC-post-quantum-hybrid §27). The halves are read through [`Floor::ed25519`] and
/// [`Floor::ml_dsa`]; each store keeps them apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Floor {
    pub version: String,
    pub signature: Vec<u8>,
}

impl Floor {
    /// The Ed25519 signature: what `GET /v1/package-floors` serves and the Server checks.
    #[must_use]
    pub fn ed25519(&self) -> &[u8] {
        fleet_protocol::package::split_pair(&self.signature)
            .map_or(&self.signature[..], |(ed25519, _)| ed25519)
    }

    /// The ML-DSA-65 signature, when the floor carries one.
    #[must_use]
    pub fn ml_dsa(&self) -> Option<&[u8]> {
        fleet_protocol::package::split_pair(&self.signature).map(|(_, ml_dsa)| ml_dsa)
    }

    /// The floor at `version` with the Ed25519 signature `ed25519` and, when given, the ML-DSA-65
    /// signature `ml_dsa`, as a store reads them apart.
    #[must_use]
    pub fn of(version: String, ed25519: Vec<u8>, ml_dsa: Option<Vec<u8>>) -> Self {
        let signature = match ml_dsa {
            Some(ml_dsa) => [ed25519, ml_dsa].concat(),
            None => ed25519,
        };
        Floor { version, signature }
    }
}

/// The floors' store (SRV-state-stores-contract-pair): the filesystem adapter keeps them in
/// `<data_dir>/package-floors.json` ([`FsFloorStore`](crate::stores::fs::FsFloorStore)), the
/// PostgreSQL adapter in `package_floors`. Each write is persisted before the act that made it is
/// answered.
pub trait FloorStore: Send + Sync {
    /// Every stored floor, by Agent type.
    ///
    /// # Errors
    /// Returns an error naming what cannot be read.
    fn load(&self) -> Result<BTreeMap<String, Floor>, String>;

    /// Stores `floor` for `agent_type` unless its version orders below the one stored, deciding
    /// from what the store holds, as another instance may have raised it since this one read it
    /// (SRV-instances-share-one-database §19).
    ///
    /// # Errors
    /// Returns an error when the floor cannot be persisted; the store is then as it was.
    fn put(&self, agent_type: &str, floor: &Floor) -> Result<Put, String>;

    /// Removes the floor of `agent_type`: `false` when there is none.
    ///
    /// # Errors
    /// Returns an error when the removal cannot be persisted; the store is then as it was.
    fn remove(&self, agent_type: &str) -> Result<bool, String>;
}

/// What the store found when it was asked to store a floor.
#[derive(Debug, PartialEq, Eq)]
pub enum Put {
    /// The floor is stored.
    Stored,
    /// The floor stored orders above the one asked for; it is this one, kept.
    Lower(Floor),
}

/// Stores `floor` in floors a store holds whole, by the rule of [`FloorStore::put`]: SemVer
/// precedence, compared here, as a database does not order SemVer.
pub(crate) fn put_into(
    floors: &mut BTreeMap<String, Floor>,
    agent_type: &str,
    floor: &Floor,
) -> Put {
    if let Some(stored) = floors.get(agent_type) {
        if below(&floor.version, &stored.version) {
            return Put::Lower(stored.clone());
        }
    }
    floors.insert(agent_type.to_string(), floor.clone());
    Put::Stored
}

/// Whether `version` orders below `stored` by SemVer precedence.
pub fn below(version: &str, stored: &str) -> bool {
    hivevm_release::version::precedence(version, stored) == Some(std::cmp::Ordering::Less)
}

/// Why a floor was not stored.
#[derive(Debug, PartialEq, Eq)]
pub enum FloorError {
    /// The type is not an Agent type, the version not SemVer, the signature not 64 bytes, or the
    /// ML-DSA-65 signature not 3 309.
    Invalid(String),
    /// The version orders below the floor stored for the type, which it names.
    Lower(String),
    /// The store could not persist it.
    Store(String),
}

/// The floors as the Server holds them: read from the store at startup, written through to it.
pub struct PackageFloors {
    store: Box<dyn FloorStore>,
    floors: Mutex<BTreeMap<String, Floor>>,
    /// The operator's public key, `[packages] verification_key`, when the Server holds it.
    verifier: Option<Box<dyn SignatureVerifier>>,
    /// The operator's ML-DSA-65 public key, `[packages] verification_key_ml_dsa`, when the Server
    /// holds it (SEC-post-quantum-hybrid §21).
    ml_dsa_verifier: Option<Box<dyn SignatureVerifier>>,
}

impl PackageFloors {
    /// The floors `store` holds. A stored floor whose type or version a write would refuse fails
    /// the open, naming it: the store holds only what was checked when it was written.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read or holds such a floor.
    pub fn open(store: Box<dyn FloorStore>) -> Result<Self, String> {
        let floors = store.load()?;
        for (agent_type, floor) in &floors {
            PackageId::new(agent_type, &floor.version)
                .map_err(|e| format!("the stored floor of {agent_type:?}: {e}"))?;
        }
        Ok(PackageFloors {
            store,
            floors: Mutex::new(floors),
            verifier: None,
            ml_dsa_verifier: None,
        })
    }

    /// Checks every floor against the operator's public key
    /// (PKG-versions-high-water-mark-floor §15) — feedback only.
    #[must_use]
    pub fn with_verifier(mut self, verifier: Option<Box<dyn SignatureVerifier>>) -> Self {
        self.verifier = verifier;
        self
    }

    /// Checks every floor's ML-DSA-65 signature against the operator's second public key
    /// (SEC-post-quantum-hybrid §21) — feedback only.
    #[must_use]
    pub fn with_ml_dsa_verifier(mut self, verifier: Option<Box<dyn SignatureVerifier>>) -> Self {
        self.ml_dsa_verifier = verifier;
        self
    }

    /// What the Server found when it checked the ML-DSA-65 signature of the floor of
    /// `agent_type` (SEC-post-quantum-hybrid §21): `Missing` without one, `Unchecked` without
    /// a key. One over another version, as an instance of 0.8.10 leaves it when it raises the
    /// floor, is `Invalid`.
    pub fn ml_dsa_state(&self, agent_type: &str, floor: &Floor) -> SignatureState {
        let Some(signature) = floor.ml_dsa() else {
            return SignatureState::Missing;
        };
        let Some(verifier) = &self.ml_dsa_verifier else {
            return SignatureState::Unchecked;
        };
        let statement = fleet_protocol::package::floor_statement(agent_type, &floor.version);
        if verifier.verifies(&statement, signature) {
            SignatureState::Valid
        } else {
            SignatureState::Invalid
        }
    }

    /// What the Server found when it checked the floor of `agent_type`: `Unchecked` without a key.
    fn state(&self, agent_type: &str, floor: &Floor) -> SignatureState {
        let Some(verifier) = &self.verifier else {
            return SignatureState::Unchecked;
        };
        let statement = fleet_protocol::package::floor_statement(agent_type, &floor.version);
        if verifier.verifies(&statement, floor.ed25519()) {
            SignatureState::Valid
        } else {
            SignatureState::Invalid
        }
    }

    /// Every floor, by Agent type, with what its signature check found.
    pub fn list(&self) -> Vec<(String, Floor, SignatureState)> {
        self.floors
            .lock()
            .expect("floors lock")
            .iter()
            .map(|(agent_type, floor)| {
                let state = self.state(agent_type, floor);
                (agent_type.clone(), floor.clone(), state)
            })
            .collect()
    }

    /// Reads the floors again from the store, as another instance set or removed one
    /// (SRV-instances-share-one-database §9 and §12),
    /// so what this instance serves is what is stored. It reads under the lock,
    /// so no write of this instance's own lands between the read and the swap.
    ///
    /// # Errors
    /// Returns an error when the store cannot be read; what is held is then kept.
    pub fn reload(&self) -> Result<(), String> {
        let mut floors = self.floors.lock().expect("floors lock");
        *floors = self.store.load()?;
        Ok(())
    }

    /// Every floor, by Agent type — what the Agent plane serves.
    pub fn all(&self) -> BTreeMap<String, Floor> {
        self.floors.lock().expect("floors lock").clone()
    }

    /// Stores the floor of `agent_type` at `version` with the Ed25519 `signature` alone, as
    /// [`put_pair`](Self::put_pair) does without an ML-DSA-65 signature.
    ///
    /// # Errors
    /// As [`put_pair`](Self::put_pair).
    pub fn put(
        &self,
        agent_type: &str,
        version: &str,
        signature: Vec<u8>,
    ) -> Result<SignatureState, FloorError> {
        self.put_pair(agent_type, version, signature, None)
    }

    /// Stores the floor of `agent_type` at `version` with `signature` and, when given, the
    /// ML-DSA-65 signature `signature_ml_dsa`, and says what the check of `signature` found. The
    /// pair is written as given, so a floor written without `signature_ml_dsa` carries none
    /// (SEC-post-quantum-hybrid §27). An `Invalid` one is stored all the same: the Server's
    /// key may lag behind the operator's, and the Client's check decides
    /// (PKG-versions-high-water-mark-floor §15).
    ///
    /// # Errors
    /// [`FloorError::Invalid`] for a type, version or signature a floor cannot have,
    /// [`FloorError::Lower`] for a version below the one stored, [`FloorError::Store`] when the
    /// floor could not be persisted; nothing is changed then.
    pub fn put_pair(
        &self,
        agent_type: &str,
        version: &str,
        signature: Vec<u8>,
        signature_ml_dsa: Option<Vec<u8>>,
    ) -> Result<SignatureState, FloorError> {
        PackageId::new(agent_type, version).map_err(FloorError::Invalid)?;
        if signature.len() != ED25519_SIGNATURE_LEN {
            return Err(FloorError::Invalid(format!(
                "a floor signature is {ED25519_SIGNATURE_LEN} bytes, as `opamp-fleetctl package \
                 floor` prints it in hex; this one is {}",
                signature.len()
            )));
        }
        if let Some(ml_dsa) = &signature_ml_dsa {
            if ml_dsa.len() != ML_DSA_65_SIGNATURE_LEN {
                return Err(FloorError::Invalid(format!(
                    "the ML-DSA-65 signature (signature_ml_dsa) of a floor is \
                     {ML_DSA_65_SIGNATURE_LEN} bytes, as `opamp-fleetctl package floor \
                     --ml-dsa-key` prints it in hex; this one is {}",
                    ml_dsa.len()
                )));
            }
        }
        let mut floors = self.floors.lock().expect("floors lock");
        let floor = Floor::of(version.to_string(), signature, signature_ml_dsa);
        // The store decides, not what this instance holds: another may have raised the floor, or
        // removed it, since this one read it.
        match self
            .store
            .put(agent_type, &floor)
            .map_err(FloorError::Store)?
        {
            Put::Stored => {
                let state = self.state(agent_type, &floor);
                floors.insert(agent_type.to_string(), floor);
                Ok(state)
            }
            Put::Lower(stored) => {
                let version = stored.version.clone();
                floors.insert(agent_type.to_string(), stored);
                Err(FloorError::Lower(version))
            }
        }
    }

    /// Removes the floor of `agent_type`: `Ok(false)` when there is none. It only stops serving
    /// the floor; a Client that kept it keeps it (PKG-versions-high-water-mark-floor §20).
    ///
    /// # Errors
    /// Returns an error when the removal could not be persisted; the floor is then kept.
    pub fn remove(&self, agent_type: &str) -> Result<bool, String> {
        let mut floors = self.floors.lock().expect("floors lock");
        let removed = self.store.remove(agent_type)?;
        floors.remove(agent_type);
        Ok(removed)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A store in memory, for the tests of the logic above the port.
    #[derive(Default)]
    pub(crate) struct Memory(pub(crate) Mutex<BTreeMap<String, Floor>>);

    impl FloorStore for Memory {
        fn load(&self) -> Result<BTreeMap<String, Floor>, String> {
            Ok(self.0.lock().expect("lock").clone())
        }
        fn put(&self, agent_type: &str, floor: &Floor) -> Result<Put, String> {
            Ok(put_into(
                &mut self.0.lock().expect("lock"),
                agent_type,
                floor,
            ))
        }
        fn remove(&self, agent_type: &str) -> Result<bool, String> {
            Ok(self.0.lock().expect("lock").remove(agent_type).is_some())
        }
    }

    /// A floor is raised or set anew, never lowered; a version equal to the stored one replaces
    /// it; a type, version or signature a floor cannot have is refused, and nothing changes.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_floor_is_raised_and_never_lowered() {
        let floors = PackageFloors::open(Box::new(Memory::default())).expect("open");
        assert_eq!(
            floors.put("otelcol", "2.0.0", vec![1; 64]),
            Ok(SignatureState::Unchecked)
        );
        assert_eq!(
            floors.put("otelcol", "1.9.4", vec![2; 64]),
            Err(FloorError::Lower("2.0.0".to_string()))
        );
        assert_eq!(
            floors.put("otelcol", "2.0.0-rc.1", vec![2; 64]),
            Err(FloorError::Lower("2.0.0".to_string())),
            "a pre-release orders below its release"
        );
        assert!(floors.put("otelcol", "2.0.0", vec![3; 64]).is_ok());
        assert!(floors.put("otelcol", "2.1.0", vec![4; 64]).is_ok());
        for (agent_type, version, signature) in [
            ("otel col", "3.0.0", vec![0; 64]),
            ("otelcol", "3.0", vec![0; 64]),
            ("otelcol", "3.0.0", vec![0; 63]),
        ] {
            assert!(
                matches!(
                    floors.put(agent_type, version, signature),
                    Err(FloorError::Invalid(_))
                ),
                "{agent_type} {version}"
            );
        }
        assert_eq!(
            floors.all().get("otelcol").map(|f| f.version.as_str()),
            Some("2.1.0")
        );
        assert_eq!(floors.remove("otelcol"), Ok(true));
        assert_eq!(floors.remove("otelcol"), Ok(false));
        assert!(
            floors.put("otelcol", "1.0.0", vec![5; 64]).is_ok(),
            "removed, a floor is set anew"
        );
    }

    /// With a key, each floor is reported valid or invalid and stored either way.
    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn a_floor_signature_is_checked_and_never_refused() {
        use ring::signature::{Ed25519KeyPair, KeyPair as _};
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).expect("key");
        let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
        let floors = PackageFloors::open(Box::new(Memory::default()))
            .expect("open")
            .with_verifier(Some(Box::new(crate::config::Ed25519Verifier::new(
                keypair.public_key().as_ref().to_vec(),
            ))));
        let good = keypair
            .sign(&fleet_protocol::package::floor_statement(
                "otelcol", "2.0.0",
            ))
            .as_ref()
            .to_vec();
        let package = keypair
            .sign(&fleet_protocol::package::statement(
                "otelcol", "2.0.0", &[0; 32],
            ))
            .as_ref()
            .to_vec();
        assert_eq!(
            floors.put("otelcol", "2.0.0", good),
            Ok(SignatureState::Valid)
        );
        assert_eq!(
            floors.put("otelcol", "2.0.0", package),
            Ok(SignatureState::Invalid),
            "a package signature is no floor, and it is stored all the same"
        );
        assert_eq!(floors.list()[0].2, SignatureState::Invalid);
    }

    /// A floor holds an ML-DSA-65 signature beside its Ed25519 one, written as given: a write
    /// without it leaves the floor without one, one of another length is refused and changes
    /// nothing, and the Server's check reads the Ed25519 signature alone.
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_floor_holds_an_ml_dsa_signature_written_as_given() {
        use ring::signature::{Ed25519KeyPair, KeyPair as _};
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).expect("key");
        let keypair = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).expect("keypair");
        let floors = PackageFloors::open(Box::new(Memory::default()))
            .expect("open")
            .with_verifier(Some(Box::new(crate::config::Ed25519Verifier::new(
                keypair.public_key().as_ref().to_vec(),
            ))));
        let good = keypair
            .sign(&fleet_protocol::package::floor_statement(
                "otelcol", "2.0.0",
            ))
            .as_ref()
            .to_vec();
        let ml_dsa = vec![9; ML_DSA_65_SIGNATURE_LEN];
        assert_eq!(
            floors.put_pair("otelcol", "2.0.0", good.clone(), Some(ml_dsa.clone())),
            Ok(SignatureState::Valid),
            "the Ed25519 half is checked"
        );
        let held = floors.all()["otelcol"].clone();
        assert_eq!(held.ed25519(), &good[..]);
        assert_eq!(held.ml_dsa(), Some(&ml_dsa[..]));
        assert_eq!(floors.list()[0].1, held);

        for short in [vec![9; ML_DSA_65_SIGNATURE_LEN - 1], Vec::new()] {
            let refused = floors.put_pair("otelcol", "2.1.0", good.clone(), Some(short));
            assert!(
                matches!(&refused, Err(FloorError::Invalid(why)) if why.contains("signature_ml_dsa")),
                "{refused:?}"
            );
        }
        assert_eq!(floors.all()["otelcol"], held, "nothing changed");

        floors.put("otelcol", "2.0.0", good.clone()).expect("put");
        let alone = floors.all()["otelcol"].clone();
        assert_eq!(alone.ml_dsa(), None, "a write without it removes it");
        assert_eq!(alone.ed25519(), &good[..]);
    }

    /// With the ML-DSA-65 key, each floor's ML-DSA-65 signature is reported valid or invalid and
    /// stored either way: one over the version before, as an instance of 0.8.10 leaves it when it
    /// raises the floor, is invalid. A floor without one is missing; without the key, one is
    /// unchecked (SEC-post-quantum-hybrid §21).
    /// Verifies: SEC-post-quantum-hybrid
    #[test]
    fn a_floor_ml_dsa_signature_is_checked_and_never_refused() {
        use ring::rand::SecureRandom as _;
        let mut seed = [0u8; 32];
        ring::rand::SystemRandom::new()
            .fill(&mut seed)
            .expect("seed");
        let key = ml_dsa::SigningKey::<ml_dsa::MlDsa65>::from_seed(&seed.into());
        let public = fleet_protocol::package::pair::MlDsa65Key::from_bytes(
            &key.expanded_key().verifying_key().encode(),
        )
        .expect("public key");
        let sign = |version: &str| {
            key.expanded_key()
                .sign_randomized(
                    &fleet_protocol::package::floor_statement("otelcol", version),
                    b"",
                    &mut ml_dsa::common::getrandom::SysRng,
                )
                .expect("sign")
                .encode()
                .to_vec()
        };
        let floors = PackageFloors::open(Box::new(Memory::default()))
            .expect("open")
            .with_ml_dsa_verifier(Some(Box::new(crate::config::MlDsa65Verifier::new(public))));
        let state = |floors: &PackageFloors| {
            let (agent_type, floor, _) = floors.list().remove(0);
            floors.ml_dsa_state(&agent_type, &floor)
        };

        floors
            .put_pair("otelcol", "2.0.0", vec![1; 64], Some(sign("2.0.0")))
            .expect("put");
        assert_eq!(state(&floors), SignatureState::Valid);
        floors
            .put_pair("otelcol", "2.1.0", vec![1; 64], Some(sign("2.0.0")))
            .expect("an invalid one is stored, never refused");
        assert_eq!(state(&floors), SignatureState::Invalid);
        assert!(floors.all()["otelcol"].ml_dsa().is_some(), "and kept");
        floors.put("otelcol", "2.1.0", vec![1; 64]).expect("put");
        assert_eq!(state(&floors), SignatureState::Missing);

        floors
            .put_pair("otelcol", "2.1.0", vec![1; 64], Some(sign("2.1.0")))
            .expect("put");
        let keyless =
            PackageFloors::open(Box::new(Memory(Mutex::new(floors.all())))).expect("open");
        assert_eq!(state(&keyless), SignatureState::Unchecked);
    }
}
