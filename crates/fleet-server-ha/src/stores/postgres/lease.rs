//! The lease every instance on one database holds while it serves
//! (SRV-instances-share-one-database §1–§3).
//!
//! A lease is a row of `leases` whose `expires_at` the database sets from its own clock, so every
//! instance reads one time. An instance takes one under a new instance id before it opens either
//! listener, renews it while it serves, and releases it at an orderly shutdown. Leases are taken
//! one at a time, under a lock for the transaction, so two instances that start together each see
//! the other's.

use std::collections::HashSet;
use std::time::Duration;

use super::{client, schema, sql, Database, Exclusive, EXCLUSIVE_LOCK, MIGRATION_LOCK};
use fleet_server::domain::lease::OpenPlanes;

/// The planes every live lease serves, read in the statement that asks: the names of each lease's
/// `planes`, which a lease of a release that records none holds as both, by the column's default
/// (SRV-instances-share-one-database §26).
const SERVED: &str = "SELECT coalesce(array_agg(DISTINCT plane), '{}') FROM leases, \
                      unnest(planes) AS plane WHERE expires_at > now()";

/// The lock a lease is taken under.
const LEASES_LOCK: &str = "hashtextextended('opamp-fleet-server-leases:' || \
                           coalesce(current_schema(), ''), 0)";

/// A lease this instance took.
#[derive(Clone, Debug)]
pub struct Taken {
    /// The instance id the lease is held under: a random UUID, not persisted.
    pub instance_id: String,
    /// The leases of instances that were gone, which this one took over: every lease that had
    /// lapsed, and the live lease of an instance that had to be alone and whose lock is free.
    pub taken_over: Vec<String>,
    /// The planes the live leases serve once this one is taken, this one's among them
    /// (SRV-instances-share-one-database §26).
    pub served: OpenPlanes,
}

/// What a lease records of its instance beyond its holder and its release, and where the lines
/// its transaction writes into a chain go: handed to each take, so no lease is taken without them.
#[derive(Clone, Default)]
pub struct Terms {
    /// The `[audit] key_label` this instance names, which its lease records and every other live
    /// lease must name too
    /// (SEC-audit-records-chained §16).
    pub audit_key_label: Option<String>,
    /// The `seq` and the hash of the last entry of the file record under `data_dir/audit/` this
    /// Server kept before its record moved into the database
    /// ([`archive_in`](super::audit::archive_in)): the take that opens the first chain the database
    /// holds records it, unless an archive is recorded already, and the chain names it as its
    /// predecessor
    /// (SEC-audit-records-chained §9).
    pub archive: Option<(u64, String)>,
    /// Where the lines a lease's transaction writes into a chain are exported to, where
    /// `[audit.export]` names a receiver
    /// (SEC-audit-records-chained §15).
    pub export: Option<fleet_server::stores::audit_export::Sink>,
    /// The planes this instance opens, which its lease records
    /// (SRV-instances-share-one-database §26).
    pub planes: OpenPlanes,
}

/// A lease this instance renewed.
#[derive(Clone, Copy, Debug)]
pub struct Renewal {
    /// The revocation list's version as the database held it at the renewal
    /// (SRV-instances-share-one-database §10).
    pub list_version: u64,
    /// The planes the live leases serve at the renewal, this one's among them
    /// (SRV-instances-share-one-database §26).
    pub served: OpenPlanes,
}

/// A new instance id: a random UUID (version 4), as text. The Server makes one at startup, before
/// its first lease, so that its log names it from then on, and one for each new lease after a lost
/// one.
///
/// # Errors
/// Returns an error when the system gives no randomness.
pub fn new_instance_id() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| "no randomness for an instance id".to_string())?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex::encode(bytes);
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

impl Database {
    /// Takes a lease under a new instance id, lapsing `lapse` after now, for `host`, on `terms`.
    ///
    /// An instance that must be alone fails when another live lease exists, naming the key that
    /// makes it alone and the number of live leases; it holds the exclusive lock already, so a
    /// live lease of an instance that had to be alone belongs to a process that is gone, and it
    /// takes that over. An instance that shares the database fails while another instance holds it
    /// alone; a live lease of one that had to be alone and whose lock is free it takes over too.
    /// A lapsed lease it takes over as well, removing it; [`Taken::taken_over`] names each.
    ///
    /// The lease is taken under the migrations' lock and refused, naming both versions, on a
    /// schema that needs a newer Server than this instance's release, which it records
    /// (SRV-instances-share-one-database §16).
    /// Such a refusal is kept: [`Database::outdated`] answers it from then on.
    ///
    /// # Errors
    /// Returns an error naming the database when it cannot be reached, and the refusals above.
    pub fn take_lease(&self, host: &str, lapse: Duration, terms: &Terms) -> Result<Taken, String> {
        self.take_lease_within(new_instance_id()?, host, lapse, super::CALL_TIMEOUT, terms)
    }

    /// [`take_lease`](Self::take_lease) under `instance_id`, one [`new_instance_id`] made, waiting
    /// at most `bound` for the answer.
    ///
    /// # Errors
    /// As [`take_lease`](Self::take_lease), and when the database does not answer within `bound`.
    pub fn take_lease_within(
        &self,
        instance_id: String,
        host: &str,
        lapse: Duration,
        bound: Duration,
        terms: &Terms,
    ) -> Result<Taken, String> {
        let exclusive = self.exclusive().clone();
        let files = terms.archive.clone();
        let host = host.to_string();
        let release = self.release();
        let audit_key = terms.audit_key_label.clone();
        let export = terms.export.clone();
        let planes: Vec<String> = terms
            .planes
            .names()
            .into_iter()
            .map(str::to_string)
            .collect();
        let taking = self.run_within(bound, move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            transaction
                .execute(&format!("SELECT pg_advisory_xact_lock({LEASES_LOCK})"), &[])
                .await
                .map_err(sql)?;
            // The schema again, under the migrations' lock: of this lease and a migration that
            // runs at once, the one later sees the other, so no instance serves on a schema it
            // does not understand
            // (SRV-instances-share-one-database §16).
            transaction
                .execute(
                    &format!("SELECT pg_advisory_xact_lock({MIGRATION_LOCK})"),
                    &[],
                )
                .await
                .map_err(sql)?;
            if let Err(refusal) = schema::check(&*transaction, release).await {
                return Ok(Err(refusal));
            }
            let live = transaction
                .query(
                    "SELECT instance_id::text, must_be_alone, audit_key_label FROM leases \
                     WHERE expires_at > now()",
                    &[],
                )
                .await
                .map_err(sql)?;
            let alone: Vec<String> = live
                .iter()
                .filter(|row| row.get::<_, bool>(1))
                .map(|row| row.get(0))
                .collect();
            let shared = live.len() - alone.len();
            match &exclusive {
                Exclusive::Alone(because) => {
                    if shared > 0 {
                        return Err(format!(
                            "this instance must be alone on the database because of {because}, \
                             and {shared} other instance{} hold{} a live lease — stop {} first, \
                             or keep the blobs in S3 and no CA key in a file",
                            if shared == 1 { "" } else { "s" },
                            if shared == 1 { "s" } else { "" },
                            if shared == 1 { "it" } else { "them" },
                        ));
                    }
                }
                Exclusive::Shared => {
                    let free: bool = transaction
                        .query_one(
                            &format!("SELECT pg_try_advisory_xact_lock_shared({EXCLUSIVE_LOCK})"),
                            &[],
                        )
                        .await
                        .map_err(sql)?
                        .get(0);
                    if !free {
                        return Err(
                            "another process holds the database alone: an instance that keeps \
                             its blobs as files ([blobs] store = \"fs\") or a CA key in a file \
                             ([client_ca] key_file, [enrolment] bootstrap_ca_key_file), or a \
                             `server-ha migrate-to-postgres` or `server-ha blobs-to-s3` still running \
                             — stop the instance, or let the command finish, first"
                                .to_string(),
                        );
                    }
                }
            }
            // Every live lease that is not taken over names the same audit key as this one, or
            // none as this one does; at a start and at a new lease after a lapse alike, a
            // differing one stops the instance
            // (SEC-audit-records-chained §16).
            if let Some(theirs) = live
                .iter()
                .filter(|row| !row.get::<_, bool>(1))
                .map(|row| row.get::<_, Option<String>>(2))
                .find(|theirs| *theirs != audit_key)
            {
                let name = |label: &Option<String>| {
                    label
                        .as_ref()
                        .map_or_else(|| "none".to_string(), |label| format!("{label:?}"))
                };
                return Ok(Err(format!(
                    "[audit] key_label is {} here and {} on a live lease of another instance — \
                     every instance on one database names the same audit key, or none",
                    name(&audit_key),
                    name(&theirs)
                )));
            }
            // A lease that has not lapsed is taken over only as that of a holder that had to be
            // alone and whose process is gone.
            let removed: Vec<(String, bool)> = transaction
                .query(
                    "DELETE FROM leases WHERE expires_at <= now() OR instance_id::text = ANY($1) \
                     RETURNING instance_id::text, expires_at <= now()",
                    &[&alone],
                )
                .await
                .map_err(sql)?
                .iter()
                .map(|row| (row.get(0), row.get(1)))
                .collect();
            // Each removed lease's chain is closed for it, and this lease's chain opened, in the
            // same transaction (SEC-audit-records-chained §7).
            let mut written = Vec::new();
            for (lapsed, by_time) in &removed {
                let ended = if *by_time {
                    super::audit::Ended::Lapsed
                } else {
                    super::audit::Ended::HolderGone
                };
                written.extend(
                    super::audit::close_lapsed(&transaction, lapsed, &instance_id, ended).await?,
                );
            }
            let taken_over: Vec<String> = removed.into_iter().map(|(id, _)| id).collect();
            written.push(
                super::audit::open_chain(&transaction, &instance_id, &host, files.as_ref()).await?,
            );
            transaction
                .execute(
                    "INSERT INTO leases \
                     (instance_id, host, must_be_alone, taken_at, renewed_at, expires_at, release, \
                     audit_key_label, planes) \
                     VALUES ($1::text::uuid, $2, $3, now(), now(), \
                     now() + make_interval(secs => $4), $5, $6, $7)",
                    &[
                        &instance_id,
                        &host,
                        &exclusive.alone(),
                        &lapse.as_secs_f64(),
                        &release,
                        &audit_key,
                        &planes,
                    ],
                )
                .await
                .map_err(sql)?;
            let served: Vec<String> = transaction
                .query_one(SERVED, &[])
                .await
                .map_err(sql)?
                .get(0);
            transaction.commit().await.map_err(sql)?;
            for line in &written {
                line.emit(export.as_ref());
            }
            Ok(Ok((instance_id, taken_over, OpenPlanes::recorded(&served))))
        })?;
        let (id, taken_over, served) = taking.map_err(|refusal| {
            let refusal = format!("{}: {refusal}", self.name());
            self.set_outdated(&refusal);
            refusal
        })?;
        // From now on this instance's sweeps mark under the lease, so that a sweep of another
        // instance leaves their marks while it lives (SRV-state-stores-contract-pair §14).
        self.sweep_under(&id);
        Ok(Taken {
            instance_id: id,
            taken_over,
            served,
        })
    }

    /// Renews the lease of `instance_id` to lapse `lapse` after now, waiting at most `bound` for
    /// the answer. Answers the revocation list's version and the planes the live leases serve,
    /// read in the same statement, or `None`
    /// when the lease is no longer live, lapsed or taken over. The instance measures its lease from
    /// before it asked.
    ///
    /// # Errors
    /// Returns an error naming the database when it does not answer within `bound`.
    pub fn renew_lease(
        &self,
        instance_id: &str,
        lapse: Duration,
        bound: Duration,
    ) -> Result<Option<Renewal>, String> {
        let id = instance_id.to_string();
        let (renewed, version, served) = self.run_within(bound, move |pool| async move {
            let client = client(&pool).await?;
            // The planes are read in the renewal's snapshot, which does not see the renewal
            // itself: a lease that is still live serves as it did, and this one is live, or the
            // renewal answers `None`.
            let row = client
                .query_one(
                    &format!(
                        "WITH renewed AS (UPDATE leases SET renewed_at = now(), \
                         expires_at = now() + make_interval(secs => $2) \
                         WHERE instance_id = $1::text::uuid AND expires_at > now() RETURNING 1) \
                         SELECT (SELECT count(*) FROM renewed), \
                         (SELECT version FROM revocation_list_version), ({SERVED})"
                    ),
                    &[&id, &lapse.as_secs_f64()],
                )
                .await
                .map_err(sql)?;
            Ok((
                row.get::<_, i64>(0),
                row.get::<_, i64>(1),
                row.get::<_, Vec<String>>(2),
            ))
        })?;
        Ok((renewed == 1).then_some(Renewal {
            list_version: super::unsigned(version),
            served: OpenPlanes::recorded(&served),
        }))
    }

    /// Takes over every lease other than `instance_id`'s that has lapsed, waiting at most `bound`
    /// for the answer, the lines it writes exported as `terms` say: what an instance does after
    /// each renewal
    /// (SRV-instances-share-one-database §18).
    /// Each lease is removed in one transaction with the closing of its audit chain,
    /// `closed_by` the chain of `instance_id`; the removal locks the lease, so one instance alone
    /// takes it. Answers the leases taken over.
    ///
    /// # Errors
    /// Returns an error naming the database when it does not answer within `bound`.
    pub fn take_over_lapsed(
        &self,
        instance_id: &str,
        bound: Duration,
        terms: &Terms,
    ) -> Result<Vec<String>, String> {
        let id = instance_id.to_string();
        let export = terms.export.clone();
        self.run_within(bound, move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            let lapsed: Vec<String> = transaction
                .query(
                    "DELETE FROM leases WHERE expires_at <= now() \
                     AND instance_id <> $1::text::uuid RETURNING instance_id::text",
                    &[&id],
                )
                .await
                .map_err(sql)?
                .iter()
                .map(|row| row.get(0))
                .collect();
            let mut written = Vec::new();
            for chain in &lapsed {
                written.extend(
                    super::audit::close_lapsed(
                        &transaction,
                        chain,
                        &id,
                        super::audit::Ended::Lapsed,
                    )
                    .await?,
                );
            }
            transaction.commit().await.map_err(sql)?;
            for line in &written {
                line.emit(export.as_ref());
            }
            Ok(lapsed)
        })
    }

    /// The instance ids of the leases that are live: what the cleanup of the staging objects in
    /// the bucket keeps (SRV-state-stores-contract-pair §16).
    ///
    /// # Errors
    /// Returns an error naming the database when it cannot be reached.
    pub fn live_leases(&self) -> Result<HashSet<String>, String> {
        self.run(|pool| async move {
            let client = client(&pool).await?;
            Ok(client
                .query(
                    "SELECT instance_id::text FROM leases WHERE expires_at > now()",
                    &[],
                )
                .await
                .map_err(sql)?
                .iter()
                .map(|row| row.get(0))
                .collect())
        })
    }

    /// Releases the lease of `instance_id`, at an orderly shutdown.
    ///
    /// # Errors
    /// Returns an error naming the database when it cannot be reached.
    pub fn release_lease(&self, instance_id: &str) -> Result<(), String> {
        let id = instance_id.to_string();
        self.run(move |pool| async move {
            let client = client(&pool).await?;
            client
                .execute(
                    "DELETE FROM leases WHERE instance_id = $1::text::uuid",
                    &[&id],
                )
                .await
                .map_err(sql)?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::TestDatabase;
    use super::*;
    use crate::stores::postgres::Opening;

    const LAPSE: Duration = Duration::from_secs(30);

    fn alone(test: &TestDatabase, because: &str) -> Result<std::sync::Arc<Database>, String> {
        Database::open(
            &test.config(),
            Opening {
                exclusive: Exclusive::Alone(because.to_string()),
                schema: Some(&test.schema),
                ..Opening::default()
            },
        )
    }

    /// An instance id is a version 4 UUID, and two are never the same.
    #[test]
    fn an_instance_id_is_a_random_uuid() {
        let (a, b) = (new_instance_id().expect("a"), new_instance_id().expect("b"));
        assert_ne!(a, b);
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
    }

    /// Every instance on one database names the same `[audit] key_label`, or none: a lease
    /// records it, and an instance whose label differs from a live lease's, a label against none
    /// included, is refused naming the key, at its start and at a new lease after a lapse alike,
    /// and the refusal is kept, so the instance stops.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn instances_on_one_database_name_the_same_audit_key() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let labelled = |label: Option<&str>| Terms {
            audit_key_label: label.map(str::to_string),
            ..Terms::default()
        };
        // Two without one both start.
        let (a, b) = (test.shared(), test.shared());
        let first = a.take_lease("host-a", LAPSE, &labelled(None)).expect("a");
        let second = b.take_lease("host-b", LAPSE, &labelled(None)).expect("b");
        let err = test
            .shared()
            .take_lease("host-c", LAPSE, &labelled(Some("audit")))
            .expect_err("a label against none");
        assert!(err.contains("[audit] key_label"), "{err}");
        assert!(err.contains("\"audit\" here and none"), "{err}");
        a.release_lease(&first.instance_id).expect("release");
        b.release_lease(&second.instance_id).expect("release");

        let first = a
            .take_lease("host-a", LAPSE, &labelled(Some("audit")))
            .expect("a with a label");
        assert_eq!(
            test.rows(&format!(
                "SELECT audit_key_label FROM leases WHERE instance_id = '{}'",
                first.instance_id
            )),
            vec![vec![Some("audit".to_string())]],
            "the lease records the label"
        );
        let differing = test.shared();
        let err = differing
            .take_lease("host-b", LAPSE, &labelled(Some("other")))
            .expect_err("a differing label");
        assert!(err.contains("\"other\" here and \"audit\""), "{err}");
        assert_eq!(differing.outdated(), Some(err), "the refusal is kept");
        let err = test
            .shared()
            .take_lease("host-b", LAPSE, &labelled(None))
            .expect_err("none against a label");
        assert!(err.contains("none here and \"audit\""), "{err}");
        test.shared()
            .take_lease("host-b", LAPSE, &labelled(Some("audit")))
            .expect("the same label");
    }

    /// Two instances that share the database each take a lease of their own and renew it; a lease
    /// that lapsed is renewed no more, and a released one is gone.
    /// Verifies: SRV-instances-share-one-database, SRV-state-stores-contract-pair
    #[test]
    fn instances_that_share_the_database_each_hold_a_lease() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let (a, b) = (test.shared(), test.shared());
        let first = a
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("a's lease");
        let second = b
            .take_lease("host-b", LAPSE, &Terms::default())
            .expect("b's lease");
        assert_ne!(first.instance_id, second.instance_id);
        assert!(a
            .renew_lease(&first.instance_id, LAPSE, LAPSE)
            .expect("renew")
            .is_some());
        test.sql(&format!(
            "UPDATE leases SET expires_at = now() WHERE instance_id = '{}'",
            second.instance_id
        ));
        assert!(
            b.renew_lease(&second.instance_id, LAPSE, LAPSE)
                .expect("asked")
                .is_none(),
            "a lapsed lease is renewed no more"
        );
        a.release_lease(&first.instance_id).expect("release");
        assert!(test
            .rows(&format!(
                "SELECT 1 FROM leases WHERE instance_id = '{}'",
                first.instance_id
            ))
            .is_empty());
    }

    /// A lease records the planes its instance opens, and its take and each renewal read the
    /// planes the live leases serve. A lease of a release that records no planes counts as
    /// serving both; a lapsed lease serves none.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_lease_records_its_planes_and_reads_the_planes_the_live_leases_serve() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.shared();
        let agent = OpenPlanes {
            agent: true,
            operator: false,
        };
        let terms = Terms {
            planes: agent,
            ..Terms::default()
        };
        let taken = database
            .take_lease("host-a", LAPSE, &terms)
            .expect("a's lease");
        assert_eq!(taken.served, agent, "the Operator plane goes unserved");
        assert_eq!(
            test.rows(&format!(
                "SELECT array_to_string(planes, ',') FROM leases WHERE instance_id = '{}'",
                taken.instance_id
            )),
            vec![vec![Some("agent".to_string())]]
        );
        let renewed = |database: &Database| {
            database
                .renew_lease(&taken.instance_id, LAPSE, LAPSE)
                .expect("renew")
                .expect("live")
                .served
        };
        assert_eq!(renewed(&database), agent);
        // A lease as a release that records no planes writes it.
        let older = "00000000-0000-4000-8000-000000000085";
        test.sql(&format!(
            "INSERT INTO leases (instance_id, host, must_be_alone, taken_at, renewed_at, \
             expires_at, release) VALUES ('{older}', 'host-0.8.5', false, now(), now(), \
             now() + interval '1 hour', '0.8.5')"
        ));
        assert_eq!(renewed(&database), OpenPlanes::BOTH);
        test.sql(&format!(
            "UPDATE leases SET expires_at = now() WHERE instance_id = '{older}'"
        ));
        assert_eq!(renewed(&database), agent, "a lapsed lease serves no plane");
        let operator = database
            .take_lease(
                "host-b",
                LAPSE,
                &Terms {
                    planes: OpenPlanes {
                        agent: false,
                        operator: true,
                    },
                    ..Terms::default()
                },
            )
            .expect("b's lease");
        assert_eq!(operator.served, OpenPlanes::BOTH);
    }

    /// The leases that are live are those not lapsed and not released: what the cleanup of the
    /// staging objects keeps.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_live_leases_are_those_neither_lapsed_nor_released() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.shared();
        let lapsed = database
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("a");
        let live = database
            .take_lease("host-b", LAPSE, &Terms::default())
            .expect("b");
        let released = database
            .take_lease("host-c", LAPSE, &Terms::default())
            .expect("c");
        test.sql(&format!(
            "UPDATE leases SET expires_at = now() WHERE instance_id = '{}'",
            lapsed.instance_id
        ));
        database
            .release_lease(&released.instance_id)
            .expect("release");
        assert_eq!(
            database.live_leases().expect("live"),
            HashSet::from([live.instance_id])
        );
    }

    /// An instance that must be alone fails startup while another live lease exists, naming the
    /// key and the number of leases; an instance that shares the database fails while one holds it
    /// alone; one that had to be alone and is gone has its lease taken over.
    /// Verifies: SRV-instances-share-one-database, SRV-state-stores-contract-pair
    #[test]
    fn an_instance_that_must_be_alone_is_alone() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let other = test.shared();
        let lease = other
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("lease");
        let lonely = alone(&test, "[blobs] store = \"fs\"").expect("the lock is free");
        let err = lonely
            .take_lease("host-b", LAPSE, &Terms::default())
            .expect_err("another lease is live");
        assert!(err.contains("[blobs] store = \"fs\""), "{err}");
        assert!(err.contains("1 other instance holds a live lease"), "{err}");
        other.release_lease(&lease.instance_id).expect("release");
        let held = lonely
            .take_lease("host-b", LAPSE, &Terms::default())
            .expect("alone now");

        let err = Database::open(
            &test.config(),
            Opening {
                schema: Some(&test.schema),
                ..Opening::default()
            },
        )
        .map(|_| ())
        .expect_err("held alone");
        assert!(err.contains("holds the database alone"), "{err}");
        assert!(err.contains("server-ha blobs-to-s3"), "{err}");
        let err = other
            .take_lease("host-c", LAPSE, &Terms::default())
            .expect_err("held alone");
        assert!(err.contains("holds the database alone"), "{err}");
        assert!(err.contains("server-ha blobs-to-s3"), "{err}");
        let err = alone(&test, "[client_ca] key_file")
            .map(|_| ())
            .expect_err("the lock is held");
        assert!(err.contains("[client_ca] key_file"), "{err}");

        // The process is gone and its lease still live: the lock went with its session.
        drop(lonely);
        let taken = test
            .shared()
            .take_lease("host-c", LAPSE, &Terms::default())
            .expect("the lock went with its session");
        assert_eq!(taken.taken_over, [held.instance_id]);
    }

    /// The live lease of an instance that had to be alone and whose process is gone is taken over
    /// before it lapses, and its chain closed with `reason` `holder_gone` and `closed_by` the
    /// chain of the instance that took it over; the record verifies.
    /// Verifies: SEC-audit-records-chained
    #[test]
    fn the_chain_of_a_gone_holders_live_lease_is_closed_as_holder_gone() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let lonely = alone(&test, "[blobs] store = \"fs\"").expect("the lock is free");
        let held = lonely
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("alone");
        drop(lonely);
        let taker = test.shared();
        let taken = taker
            .take_lease("host-b", LAPSE, &Terms::default())
            .expect("the lock went with its session");
        assert_eq!(taken.taken_over, std::slice::from_ref(&held.instance_id));
        let closing = test.rows(&format!(
            "SELECT line FROM audit_entries WHERE chain = '{}' ORDER BY seq DESC LIMIT 1",
            held.instance_id
        ));
        let closing = closing[0][0].clone().expect("line");
        assert!(
            closing.contains("audit.chain_closed")
                && closing.contains("\"reason\":\"holder_gone\"")
                && closing.contains(&format!("\"closed_by\":\"{}\"", taken.instance_id)),
            "{closing}"
        );
        let verified = super::super::audit::verify(&taker, None, None).expect("verify");
        assert!(!verified.failed, "{:?}", verified.lines);
    }

    /// A lease that lapsed is taken over by the next instance that takes one, which names it; a
    /// live lease of an instance that shares the database is not.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_lapsed_lease_is_taken_over_and_named() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let (a, b, c) = (test.shared(), test.shared(), test.shared());
        let lapsed = a
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("a's lease");
        let live = b
            .take_lease("host-b", LAPSE, &Terms::default())
            .expect("b's lease");
        test.sql(&format!(
            "UPDATE leases SET expires_at = now() WHERE instance_id = '{}'",
            lapsed.instance_id
        ));
        let taken = c
            .take_lease("host-c", LAPSE, &Terms::default())
            .expect("c's lease");
        assert_eq!(taken.taken_over, [lapsed.instance_id]);
        assert!(!taken.taken_over.contains(&live.instance_id));
    }

    /// What a log writes, collected.
    #[derive(Clone, Default)]
    struct Collected(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Collected {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("log").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// The lines `take` logs.
    fn logged<T>(take: impl FnOnce() -> T) -> (T, Vec<String>) {
        let collected = Collected::default();
        let writer = collected.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_writer(move || writer.clone())
            .finish();
        let taken = tracing::subscriber::with_default(subscriber, take);
        let lines = String::from_utf8(collected.0.lock().expect("log").clone())
            .expect("utf-8")
            .lines()
            .map(str::to_string)
            .collect();
        (taken, lines)
    }

    /// An instance that takes over the lapsed lease of another logs its own instance id and the
    /// lapsed one as a takeover; one that takes a new lease after losing its own logs the lapsed
    /// one as its own, never as an instance that is gone
    /// (SRV-instances-share-one-database §1 and §3).
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_take_names_a_lapsed_lease_as_a_takeover_or_as_its_own() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let times = fleet_server::config::LeaseTimes {
            renew: Duration::from_secs(10),
            lapse: LAPSE,
        };
        let lapse = |id: &str| {
            test.sql(&format!(
                "UPDATE leases SET expires_at = now() WHERE instance_id = '{id}'"
            ));
        };
        let (a, b) = (test.shared(), test.shared());
        let gone = a
            .take_lease("host-a", LAPSE, &Terms::default())
            .expect("a's lease");
        lapse(&gone.instance_id);
        let (taken, lines) = logged(|| {
            crate::instance::take_in_time(
                &b,
                &fleet_server::clock::Elapsed::monotonic(),
                times,
                "host-b",
                new_instance_id().expect("id"),
                None,
                &Terms::default(),
            )
            .expect("b's lease")
        });
        let takeover = lines
            .iter()
            .find(|line| line.contains("took over the lease"))
            .unwrap_or_else(|| panic!("no takeover logged: {lines:?}"));
        assert!(
            takeover.contains(&format!("instance_id={}", taken.instance_id)),
            "{takeover}"
        );
        assert!(
            takeover.contains(&format!("taken_over={}", gone.instance_id)),
            "{takeover}"
        );

        // b loses its lease and takes a new one: its own lapsed lease is no takeover.
        lapse(&taken.instance_id);
        let (again, lines) = logged(|| {
            crate::instance::take_in_time(
                &b,
                &fleet_server::clock::Elapsed::monotonic(),
                times,
                "host-b",
                new_instance_id().expect("id"),
                Some(&taken.instance_id),
                &Terms::default(),
            )
            .expect("b's new lease")
        });
        assert_eq!(again.taken_over, std::slice::from_ref(&taken.instance_id));
        assert!(
            !lines.iter().any(|line| line.contains("took over")),
            "{lines:?}"
        );
        let own = lines
            .iter()
            .find(|line| line.contains("own lapsed lease"))
            .unwrap_or_else(|| panic!("the own lapsed lease is not logged: {lines:?}"));
        assert!(
            own.contains(&format!("lapsed={}", taken.instance_id)),
            "{own}"
        );
    }
}
