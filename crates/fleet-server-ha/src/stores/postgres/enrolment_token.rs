//! The enrolment tokens in PostgreSQL (SEC-enrolment-bootstrap-or-token §13): the PostgreSQL
//! adapter behind
//! [`EnrolmentTokenStore`](fleet_server::trust::enrolment_token::EnrolmentTokenStore), one row per
//! token in `enrolment_tokens`, the keys it filed in the row. Every act reads the table, so every
//! instance on the database admits the same tokens and sees a deletion at once; a filing holds the
//! token's row while it checks the end and `max_hosts` and counts the key, so instances filing at
//! once never file more keys than `max_hosts` between them.

use std::sync::Arc;

use serde_json::Value;

use super::Cached as GenericClient;
use super::{client, signed, sql, unsigned, Database};
use fleet_server::trust::enrolment_token::{EnrolmentTokenStore, Filing, Token, FIRST_RELEASE};

/// The columns a token is read from, in [`from_row`]'s order.
const COLUMNS: &str = "id, secret_sha256, subject, issued_ms, not_after_ms, max_hosts, filed";

/// The record in `enrolment_tokens`.
pub struct PgEnrolmentTokenStore {
    database: Arc<Database>,
}

impl PgEnrolmentTokenStore {
    /// The adapter on `database`.
    #[must_use]
    pub fn new(database: Arc<Database>) -> Self {
        PgEnrolmentTokenStore { database }
    }
}

impl EnrolmentTokenStore for PgEnrolmentTokenStore {
    fn list(&self) -> Result<Vec<Token>, String> {
        self.database.run(|pool| async move {
            let client = client(&pool).await?;
            read_all(&client).await
        })
    }

    fn get(&self, id: &str) -> Result<Option<Token>, String> {
        let id = id.to_string();
        self.database.run(move |pool| async move {
            let client = client(&pool).await?;
            client
                .query_opt(
                    &format!("SELECT {COLUMNS} FROM enrolment_tokens WHERE id = $1"),
                    &[&id],
                )
                .await
                .map_err(sql)?
                .map(|row| from_row(&row))
                .transpose()
        })
    }

    fn insert(&self, token: &Token) -> Result<(), String> {
        let token = token.clone();
        self.database.run(move |pool| async move {
            let client = client(&pool).await?;
            write(&client, &token).await
        })
    }

    fn remove(&self, id: &str) -> Result<bool, String> {
        let id = id.to_string();
        self.database.run(move |pool| async move {
            let client = client(&pool).await?;
            let removed = client
                .execute("DELETE FROM enrolment_tokens WHERE id = $1", &[&id])
                .await
                .map_err(sql)?;
            Ok(removed > 0)
        })
    }

    /// The token's row is held for update while its end, its keys and `max_hosts` are read and
    /// the key is added, so a second filing on another instance waits and then counts this one.
    fn file(&self, id: &str, key: &str, now_ms: u64) -> Result<Filing, String> {
        let (id, key) = (id.to_string(), key.to_string());
        self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            let Some(row) = transaction
                .query_opt(
                    "SELECT not_after_ms, max_hosts, filed FROM enrolment_tokens \
                     WHERE id = $1 FOR UPDATE",
                    &[&id],
                )
                .await
                .map_err(sql)?
            else {
                return Ok(Filing::Gone);
            };
            let (not_after_ms, max_hosts, filed): (i64, i32, Vec<String>) =
                (row.get(0), row.get(1), row.get(2));
            if now_ms >= unsigned(not_after_ms) {
                return Ok(Filing::Gone);
            }
            if filed.contains(&key) {
                return Ok(Filing::Held);
            }
            if filed.len() >= usize::try_from(max_hosts).unwrap_or(0) {
                return Ok(Filing::Full);
            }
            transaction
                .execute(
                    "UPDATE enrolment_tokens SET filed = array_append(filed, $2) WHERE id = $1",
                    &[&id, &key],
                )
                .await
                .map_err(sql)?;
            transaction.commit().await.map_err(sql)?;
            Ok(Filing::Filed)
        })
    }

    fn unfile(&self, id: &str, key: &str) -> Result<(), String> {
        let (id, key) = (id.to_string(), key.to_string());
        self.database.run(move |pool| async move {
            let client = client(&pool).await?;
            client
                .execute(
                    "UPDATE enrolment_tokens SET filed = array_remove(filed, $2) WHERE id = $1",
                    &[&id, &key],
                )
                .await
                .map_err(sql)?;
            Ok(())
        })
    }

    /// A live lease of a release before [`FIRST_RELEASE`] holds requests by token back: its
    /// instance reads the queue and could not read one (SRV-instances-share-one-database §16).
    fn held_back(&self) -> Result<Option<String>, String> {
        self.database.run(|pool| async move {
            let client = client(&pool).await?;
            Ok(super::schema::lease_older_than(&**client, FIRST_RELEASE)
                .await?
                .map(|(instance_id, release)| {
                    format!(
                        "the live lease {instance_id} is of Server {release}, which cannot read \
                         a request by token"
                    )
                }))
        })
    }
}

/// Every token, the oldest issue first, ties by id.
pub(crate) async fn read_all(client: &impl GenericClient) -> Result<Vec<Token>, String> {
    client
        .query(
            &format!("SELECT {COLUMNS} FROM enrolment_tokens ORDER BY issued_ms, id"),
            &[],
        )
        .await
        .map_err(sql)?
        .iter()
        .map(from_row)
        .collect()
}

/// Creates or replaces one token inside the caller's transaction: what an issue and an import
/// write.
pub(crate) async fn write(client: &impl GenericClient, token: &Token) -> Result<(), String> {
    let subject = serde_json::to_value(&token.subject).expect("subject values serialize");
    let max_hosts = i32::try_from(token.max_hosts).map_err(|_| {
        format!(
            "token {}: max_hosts {} too large",
            token.id, token.max_hosts
        )
    })?;
    client
        .execute(
            "INSERT INTO enrolment_tokens (id, secret_sha256, subject, issued_ms, not_after_ms, \
             max_hosts, filed) VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT (id) DO UPDATE \
             SET secret_sha256 = EXCLUDED.secret_sha256, subject = EXCLUDED.subject, \
             issued_ms = EXCLUDED.issued_ms, not_after_ms = EXCLUDED.not_after_ms, \
             max_hosts = EXCLUDED.max_hosts, filed = EXCLUDED.filed",
            &[
                &token.id,
                &token.secret_sha256,
                &subject,
                &signed(token.issued_ms),
                &signed(token.not_after_ms),
                &max_hosts,
                &token.filed,
            ],
        )
        .await
        .map_err(sql)?;
    Ok(())
}

fn from_row(row: &tokio_postgres::Row) -> Result<Token, String> {
    let id: String = row.get(0);
    let subject = serde_json::from_value(row.get::<_, Value>(2))
        .map_err(|e| format!("enrolment token {id:?} does not decode: {e}"))?;
    Ok(Token {
        secret_sha256: row.get(1),
        subject,
        issued_ms: unsigned(row.get(3)),
        not_after_ms: unsigned(row.get(4)),
        max_hosts: u32::try_from(row.get::<_, i32>(5)).unwrap_or(0),
        filed: row.get(6),
        id,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::postgres::testing::TestDatabase;
    use fleet_server::stores::fs::FsEnrolmentTokenStore;
    use fleet_server::trust::enrolment_token::contract;

    /// Verifies: SRV-state-stores-contract-pair, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_enrolment_token_port_contract_holds_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        contract(&|| Box::new(FsEnrolmentTokenStore::open(dir.path())));
    }

    /// Verifies: SRV-state-stores-contract-pair, SEC-enrolment-bootstrap-or-token
    #[test]
    fn the_enrolment_token_port_contract_holds_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        contract(&|| Box::new(PgEnrolmentTokenStore::new(database.clone())));
    }

    /// Two instances file a key each under a token with one place left, behind a barrier, round
    /// after round, and exactly one key is filed each time (SEC-enrolment-bootstrap-or-token §13).
    /// Verifies: SEC-enrolment-bootstrap-or-token, SRV-instances-share-one-database
    #[test]
    fn two_instances_filing_at_once_never_pass_max_hosts() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        let stores = [
            PgEnrolmentTokenStore::new(database.clone()),
            PgEnrolmentTokenStore::new(database.clone()),
        ];
        const ROUNDS: usize = 20;
        for round in 0..ROUNDS {
            let id = format!("t{round:02}");
            stores[0]
                .insert(&fleet_server::trust::enrolment_token::tests::token(
                    &id, 1_000, 1,
                ))
                .expect("insert");
            let barrier = std::sync::Barrier::new(2);
            let filed: Vec<Filing> = std::thread::scope(|scope| {
                let racers: Vec<_> = stores
                    .iter()
                    .enumerate()
                    .map(|(racer, store)| {
                        let (barrier, id) = (&barrier, &id);
                        scope.spawn(move || {
                            barrier.wait();
                            store.file(id, &format!("key{racer}"), 10).expect("file")
                        })
                    })
                    .collect();
                racers
                    .into_iter()
                    .map(|r| r.join().expect("racer"))
                    .collect()
            });
            filed_once(&filed, round);
            assert_eq!(
                stores[1].get(&id).expect("get").expect("token").filed.len(),
                1,
                "round {round}"
            );
        }
    }

    fn filed_once(filed: &[Filing], round: usize) {
        let mut sorted = filed.to_vec();
        sorted.sort_by_key(|filing| *filing == Filing::Full);
        assert_eq!(sorted, [Filing::Filed, Filing::Full], "round {round}");
    }
}
