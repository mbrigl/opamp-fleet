//! The floors in PostgreSQL (PKG-versions-high-water-mark-floor §15): the PostgreSQL adapter behind
//! [`FloorStore`](crate::domain::floors::FloorStore) — one row per Agent type.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::Cached as GenericClient;

use super::{client, sql, Database};
use crate::domain::changed::Changed;
use crate::domain::floors::{below, Floor, FloorStore, Put};

/// The floors in `package_floors`.
pub struct PgFloorStore {
    database: Arc<Database>,
}

impl PgFloorStore {
    /// The adapter on `database`.
    #[must_use]
    pub fn new(database: Arc<Database>) -> Self {
        PgFloorStore { database }
    }
}

impl FloorStore for PgFloorStore {
    fn load(&self) -> Result<BTreeMap<String, Floor>, String> {
        self.database.run(|pool| async move {
            let client = client(&pool).await?;
            read_all(&client).await
        })
    }

    /// One transaction on the type's row: a new type's row is created, and a stored one is read
    /// under a row lock and compared, so two instances cannot both pass the check on what each
    /// held in memory.
    fn put(&self, agent_type: &str, floor: &Floor) -> Result<Put, String> {
        let (agent_type, floor) = (agent_type.to_string(), floor.clone());
        self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            // A row another instance removes between the insert and the read is inserted again:
            // the type then has no floor to compare with.
            let mut attempts = 0;
            loop {
                attempts += 1;
                let (ed25519, ml_dsa) = halves(&floor);
                let created = transaction
                    .execute(
                        "INSERT INTO package_floors (agent_type, version, signature, \
                         signature_ml_dsa) VALUES ($1, $2, $3, $4) \
                         ON CONFLICT (agent_type) DO NOTHING",
                        &[&agent_type, &floor.version, &ed25519, &ml_dsa],
                    )
                    .await
                    .map_err(sql)?;
                if created == 1 {
                    break;
                }
                let Some(row) = transaction
                    .query_opt(
                        "SELECT agent_type, version, signature, signature_ml_dsa \
                         FROM package_floors WHERE agent_type = $1 FOR UPDATE",
                        &[&agent_type],
                    )
                    .await
                    .map_err(sql)?
                else {
                    if attempts < 3 {
                        continue;
                    }
                    return Err(format!(
                        "the floor of {agent_type} kept changing under the write; try again"
                    ));
                };
                // A stored floor no Client can verify holds nothing: any write replaces it.
                if let Some((_, stored)) = floor_of(&row) {
                    if below(&floor.version, &stored.version) {
                        return Ok(Put::Lower(stored));
                    }
                }
                write(&transaction, &agent_type, &floor).await?;
                break;
            }
            super::notify::notify(&transaction, Changed::Floor, &agent_type).await?;
            transaction.commit().await.map_err(sql)?;
            Ok(Put::Stored)
        })
    }

    fn remove(&self, agent_type: &str) -> Result<bool, String> {
        let agent_type = agent_type.to_string();
        self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            let removed = transaction
                .execute(
                    "DELETE FROM package_floors WHERE agent_type = $1",
                    &[&agent_type],
                )
                .await
                .map_err(sql)?;
            if removed == 0 {
                return Ok(false);
            }
            super::notify::notify(&transaction, Changed::Floor, &agent_type).await?;
            transaction.commit().await.map_err(sql)?;
            Ok(true)
        })
    }
}

/// Every floor the table holds, by Agent type.
pub(crate) async fn read_all(
    client: &impl GenericClient,
) -> Result<BTreeMap<String, Floor>, String> {
    Ok(client
        .query(
            "SELECT agent_type, version, signature, signature_ml_dsa FROM package_floors",
            &[],
        )
        .await
        .map_err(sql)?
        .iter()
        .filter_map(floor_of)
        .collect())
}

/// The floor a row of `agent_type, version, signature, signature_ml_dsa` holds. An instance of
/// 0.8.10 names `signature_ml_dsa` in no statement: raising a floor it leaves the ML-DSA-65
/// signature of the version before, which a Client with both keys then refuses to keep
/// (PKG-signatures-hybrid-ml-dsa §12). A half whose length is not a signature's is read as
/// absent, and warned of, rather than failing every floor. A row whose Ed25519 signature is not
/// 64 bytes, which no write of any release stores, is not read at all, and warned of: no Client
/// verifies it, and its bytes would otherwise read as a pair.
fn floor_of(row: &tokio_postgres::Row) -> Option<(String, Floor)> {
    let agent_type: String = row.get(0);
    let signature: Vec<u8> = row.get(2);
    if signature.len() != fleet_core::package::ED25519_SIGNATURE_LEN {
        tracing::warn!(
            agent_type,
            ed25519 = signature.len(),
            "the floor is not read: its signature is not the 64 bytes of an Ed25519 one; write \
             the floor again"
        );
        return None;
    }
    let mut ml_dsa: Option<Vec<u8>> = row.get(3);
    if let Some(half) = &ml_dsa {
        if half.len() != fleet_core::package::ML_DSA_65_SIGNATURE_LEN {
            tracing::warn!(
                agent_type,
                ed25519 = signature.len(),
                ml_dsa_65 = half.len(),
                "the floor's ML-DSA-65 signature is read as absent: its pair is not the lengths \
                 of one; write the floor again with both signatures"
            );
            ml_dsa = None;
        }
    }
    let floor = Floor::of(row.get(1), signature, ml_dsa);
    Some((agent_type, floor))
}

/// The Ed25519 and the ML-DSA-65 signature of `floor`, as the columns hold them.
fn halves(floor: &Floor) -> (Vec<u8>, Option<Vec<u8>>) {
    (floor.ed25519().to_vec(), floor.ml_dsa().map(<[u8]>::to_vec))
}

/// Stores the floor of `agent_type`, replacing the one stored, in one statement.
pub(crate) async fn write(
    client: &impl GenericClient,
    agent_type: &str,
    floor: &Floor,
) -> Result<(), String> {
    let (ed25519, ml_dsa) = halves(floor);
    client
        .execute(
            "INSERT INTO package_floors (agent_type, version, signature, signature_ml_dsa) \
             VALUES ($1, $2, $3, $4) ON CONFLICT (agent_type) DO UPDATE SET \
             version = EXCLUDED.version, signature = EXCLUDED.signature, \
             signature_ml_dsa = EXCLUDED.signature_ml_dsa",
            &[&agent_type, &floor.version, &ed25519, &ml_dsa],
        )
        .await
        .map_err(sql)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::floors::{FloorError, PackageFloors};
    use crate::domain::packages::SignatureState;
    use crate::stores::fs::FsFloorStore;
    use crate::stores::postgres::testing::TestDatabase;

    /// The floors through the port on either store: none at first; a `PUT` stored and read back
    /// by a Server opened anew; one below the stored floor refused and nothing changed; a
    /// `DELETE` gone after a reopen.
    fn contract(open: &dyn Fn() -> Box<dyn FloorStore>) {
        // The port itself, past any memory: a floor below the stored one is answered with the
        // stored one, and a type without a floor is not removed.
        let port = open();
        let two = Floor {
            version: "2.0.0".to_string(),
            signature: vec![7; 64],
        };
        assert_eq!(port.put("port", &two), Ok(Put::Stored));
        let stale = Floor {
            version: "1.5.0".to_string(),
            signature: vec![8; 64],
        };
        assert_eq!(port.put("port", &stale), Ok(Put::Lower(two.clone())));
        assert_eq!(port.remove("port"), Ok(true));
        assert_eq!(port.remove("port"), Ok(false), "gone already");

        let floors = PackageFloors::open(open()).expect("open");
        assert!(floors.all().is_empty());
        assert_eq!(
            floors.put("otelcol", "2.0.0", vec![7; 64]),
            Ok(SignatureState::Unchecked)
        );
        floors.put("promtail", "3.1.0", vec![8; 64]).expect("put");
        let reopened = PackageFloors::open(open()).expect("reopen");
        assert_eq!(
            reopened.all().get("otelcol"),
            Some(&Floor {
                version: "2.0.0".to_string(),
                signature: vec![7; 64],
            })
        );
        assert_eq!(
            reopened.put("otelcol", "1.0.0", vec![9; 64]),
            Err(FloorError::Lower("2.0.0".to_string()))
        );
        assert_eq!(
            PackageFloors::open(open())
                .expect("reopen")
                .all()
                .get("otelcol")
                .map(|floor| floor.version.clone()),
            Some("2.0.0".to_string())
        );
        reopened
            .put("otelcol", "2.1.0", vec![9; 64])
            .expect("raise");
        assert_eq!(reopened.remove("promtail"), Ok(true));
        let after = PackageFloors::open(open()).expect("reopen").all();
        assert_eq!(after.keys().collect::<Vec<_>>(), ["otelcol"]);
        assert_eq!(after["otelcol"].version, "2.1.0");
    }

    /// A floor's ML-DSA-65 signature through the port on either store: stored beside the Ed25519
    /// one and read back by a Server opened anew, answered with the stored floor to a write below
    /// it, and removed by a write without it (PKG-signatures-hybrid-ml-dsa §12).
    fn pair_contract(open: &dyn Fn() -> Box<dyn FloorStore>) {
        let ml_dsa = vec![5; fleet_core::package::ML_DSA_65_SIGNATURE_LEN];
        let floors = PackageFloors::open(open()).expect("open");
        floors
            .put_pair("otelcol", "2.0.0", vec![7; 64], Some(ml_dsa.clone()))
            .expect("put");
        floors.put("promtail", "1.0.0", vec![8; 64]).expect("put");
        let reopened = PackageFloors::open(open()).expect("reopen").all();
        assert_eq!(reopened["otelcol"].ed25519(), &[7; 64][..]);
        assert_eq!(reopened["otelcol"].ml_dsa(), Some(&ml_dsa[..]));
        assert_eq!(reopened["promtail"].ml_dsa(), None);
        let port = open();
        assert_eq!(
            port.put(
                "otelcol",
                &Floor {
                    version: "1.0.0".to_string(),
                    signature: vec![9; 64],
                }
            ),
            Ok(Put::Lower(reopened["otelcol"].clone())),
            "the stored floor, with both signatures"
        );
        floors.put("otelcol", "2.1.0", vec![9; 64]).expect("raise");
        let after = PackageFloors::open(open()).expect("reopen").all();
        assert_eq!(after["otelcol"].ml_dsa(), None, "written as given");
        assert_eq!(after["otelcol"].ed25519(), &[9; 64][..]);
    }

    /// The file names `signature_ml_dsa` only for a floor that carries one, so a file of floors
    /// without one is the file the release before wrote.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_floor_pair_holds_on_the_filesystem_and_alone_writes_the_file_of_before() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("package-floors.json");
        let floors = PackageFloors::open(Box::new(FsFloorStore::open(dir.path()))).expect("open");
        floors.put("otelcol", "2.0.0", vec![7; 64]).expect("put");
        assert_eq!(
            std::fs::read_to_string(&file).expect("read"),
            format!(
                "{{\n  \"otelcol\": {{\n    \"version\": \"2.0.0\",\n    \"signature\": \"{}\"\n  }}\n}}",
                hex::encode([7; 64])
            ),
            "the file of before"
        );
        floors.remove("otelcol").expect("remove");
        pair_contract(&|| Box::new(FsFloorStore::open(dir.path())));
        let text = std::fs::read_to_string(&file).expect("read");
        assert!(!text.contains("signature_ml_dsa"), "{text}");
        floors
            .put_pair(
                "otelcol",
                "3.0.0",
                vec![7; 64],
                Some(vec![5; fleet_core::package::ML_DSA_65_SIGNATURE_LEN]),
            )
            .expect("put");
        let text = std::fs::read_to_string(&file).expect("read");
        assert!(text.contains("\"signature_ml_dsa\""), "{text}");
        assert_eq!(text.matches("signature_ml_dsa").count(), 1, "{text}");

        // A half that is no ML-DSA-65 signature fails the open, naming it.
        std::fs::write(
            &file,
            serde_json::json!({"otelcol": {
                "version": "2.0.0", "signature": hex::encode([7; 64]), "signature_ml_dsa": "0011",
            }})
            .to_string(),
        )
        .expect("write");
        let error = PackageFloors::open(Box::new(FsFloorStore::open(dir.path())))
            .map(|_| ())
            .expect_err("refused");
        assert!(error.contains("signature_ml_dsa"), "{error}");
    }

    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_floor_pair_holds_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        pair_contract(&|| Box::new(PgFloorStore::new(database.clone())));
    }

    /// The rows an instance of 0.8.10 leaves load: one it raised beside the ML-DSA-65 signature
    /// of the version before is read as it stands, which a Client with both keys refuses to keep,
    /// and a half of the wrong length is read as absent.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn the_floors_an_instance_of_0_8_10_leaves_load() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        let store = PgFloorStore::new(database.clone());
        let floors =
            PackageFloors::open(Box::new(PgFloorStore::new(database.clone()))).expect("open");
        let ml_dsa = vec![5; fleet_core::package::ML_DSA_65_SIGNATURE_LEN];
        floors
            .put_pair("otelcol", "2.0.0", vec![7; 64], Some(ml_dsa.clone()))
            .expect("put");
        // What 0.8.10 writes when it raises the floor: version and signature, nothing else.
        test.sql(&format!(
            "UPDATE package_floors SET version = '3.0.0', signature = decode('{ed25519}', 'hex') \
             WHERE agent_type = 'otelcol'; \
             INSERT INTO package_floors (agent_type, version, signature, signature_ml_dsa) \
             VALUES ('promtail', '1.0.0', decode('{ed25519}', 'hex'), decode('0011', 'hex'))",
            ed25519 = hex::encode([8; 64]),
        ));
        let loaded = store.load().expect("load");
        assert_eq!(loaded["otelcol"].version, "3.0.0");
        assert_eq!(loaded["otelcol"].ed25519(), &[8; 64][..]);
        assert_eq!(
            loaded["otelcol"].ml_dsa(),
            Some(&ml_dsa[..]),
            "the stale half"
        );
        assert_eq!(loaded["promtail"].ml_dsa(), None, "read as absent");
        assert_eq!(loaded["promtail"].ed25519(), &[8; 64][..]);
    }

    /// A floors file whose Ed25519 signature is not 64 bytes, a pair's length included, or whose
    /// ML-DSA-65 signature is not 3 309, fails the open naming the type: none reads as a pair.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_floors_file_with_a_signature_of_another_length_is_refused() {
        let ml_dsa = hex::encode([5u8; fleet_core::package::ML_DSA_65_SIGNATURE_LEN]);
        for (what, signature, half) in [
            (
                "a pair's length alone",
                hex::encode([7u8; fleet_core::package::PAIR_LEN]),
                None,
            ),
            ("63 bytes", hex::encode([7u8; 63]), None),
            (
                "63 bytes beside a half",
                hex::encode([7u8; 63]),
                Some(ml_dsa.clone()),
            ),
            (
                "a half of 64 bytes",
                hex::encode([7u8; 64]),
                Some(hex::encode([5u8; 64])),
            ),
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let mut floor = serde_json::json!({"version": "2.0.0", "signature": signature});
            if let Some(half) = half {
                floor["signature_ml_dsa"] = half.into();
            }
            std::fs::write(
                dir.path().join("package-floors.json"),
                serde_json::json!({ "otelcol": floor }).to_string(),
            )
            .expect("write");
            let error = PackageFloors::open(Box::new(FsFloorStore::open(dir.path())))
                .map(|_| ())
                .expect_err(what);
            assert!(error.contains("\"otelcol\""), "{what}: {error}");
        }
    }

    /// A row whose Ed25519 signature is not 64 bytes, a pair's length included, is not read, and
    /// a write replaces it; a half of another length beside a good signature is read as absent.
    /// Verifies: PKG-signatures-hybrid-ml-dsa
    #[test]
    fn a_floor_row_with_a_signature_of_another_length_is_not_read_as_a_pair() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        test.sql(&format!(
            "INSERT INTO package_floors (agent_type, version, signature, signature_ml_dsa) VALUES \
             ('pair-long', '2.0.0', decode('{pair}', 'hex'), NULL), \
             ('short', '2.0.0', decode('{short}', 'hex'), decode('{ml_dsa}', 'hex')), \
             ('half', '2.0.0', decode('{good}', 'hex'), decode('{good}', 'hex'))",
            pair = "07".repeat(fleet_core::package::PAIR_LEN),
            short = "07".repeat(63),
            good = "07".repeat(64),
            ml_dsa = "05".repeat(fleet_core::package::ML_DSA_65_SIGNATURE_LEN),
        ));
        let store = PgFloorStore::new(database.clone());
        let loaded = store.load().expect("load");
        assert_eq!(loaded.keys().collect::<Vec<_>>(), ["half"]);
        assert_eq!(loaded["half"].ml_dsa(), None, "read as absent");
        assert_eq!(loaded["half"].ed25519(), &[7; 64][..]);
        let floor = Floor {
            version: "1.0.0".to_string(),
            signature: vec![9; 64],
        };
        assert_eq!(store.put("pair-long", &floor), Ok(Put::Stored));
        assert_eq!(store.load().expect("load").get("pair-long"), Some(&floor));
    }

    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn the_floor_port_contract_holds_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        contract(&|| Box::new(FsFloorStore::open(dir.path())));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = std::fs::metadata(dir.path().join("package-floors.json"))
                .expect("meta")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        std::fs::write(dir.path().join("package-floors.json"), "{").expect("corrupt");
        let error = PackageFloors::open(Box::new(FsFloorStore::open(dir.path())))
            .map(|_| ())
            .expect_err("refused");
        assert!(error.contains("package-floors.json"), "{error}");
    }

    /// Verifies: PKG-versions-high-water-mark-floor
    #[test]
    fn the_floor_port_contract_holds_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        contract(&|| Box::new(PgFloorStore::new(database.clone())));
    }
}
