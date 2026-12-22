//! Deployments in PostgreSQL (SRV-state-stores-contract-pair §6): the PostgreSQL adapter behind
//! [`DeploymentBackend`](fleet_server::domain::deployments::DeploymentBackend) — one row per
//! Deployment and one per member, each call one transaction on the rows it names
//! (SRV-instances-share-one-database §19).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::Cached as GenericClient;

use super::{client, snapshot, sql, Database};
use fleet_server::domain::changed::Changed;
use fleet_server::domain::configs::validate_name;
use fleet_server::domain::deployments::{
    check_selector, no_configuration, no_package, not_held, Change, Deployment, DeploymentBackend,
    DeploymentError, Member,
};
use fleet_server::domain::packages::PackageId;

/// The Deployments in `deployments`.
pub struct PgDeploymentBackend {
    database: Arc<Database>,
}

impl PgDeploymentBackend {
    /// The adapter on `database`.
    #[must_use]
    pub fn new(database: Arc<Database>) -> Self {
        PgDeploymentBackend { database }
    }
}

impl DeploymentBackend for PgDeploymentBackend {
    /// The Deployments and their members in one snapshot: a Deployment another instance commits
    /// with its members between the statements is read whole or not at all, never a member of a
    /// Deployment the first statement did not see.
    fn load(&self) -> Result<Vec<Deployment>, String> {
        self.database.run(|pool| async move {
            let mut client = client(&pool).await?;
            let transaction = snapshot(&mut client).await?;
            let deployments = read(&transaction, None).await?;
            transaction.commit().await.map_err(sql)?;
            Ok(deployments)
        })
    }

    /// The Deployment's row alone: a new one holds no member, a stored one keeps its members.
    fn save(&self, name: &str, selector: &BTreeMap<String, String>) -> Result<Deployment, String> {
        let name = name.to_string();
        let selector = serde_json::to_value(selector).expect("a Selector serializes");
        self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            // `packages` and `configurations` mirrored the member rows; no release reads them,
            // so a new row takes their defaults and nothing names them after
            // (SRV-state-stores-contract-pair §22).
            transaction
                .execute(
                    "INSERT INTO deployments (name, selector) VALUES ($1, $2) \
                     ON CONFLICT (name) DO UPDATE SET selector = EXCLUDED.selector",
                    &[&name, &selector],
                )
                .await
                .map_err(sql)?;
            let deployment = one(&transaction, &name).await?;
            super::notify::notify(&transaction, Changed::Deployment, &name).await?;
            transaction.commit().await.map_err(sql)?;
            Ok(deployment)
        })
    }

    /// One transaction: the Deployment's row is held `FOR UPDATE`, the change decided from the
    /// member rows it reads then, and the rows it names written.
    fn amend(&self, name: &str, change: &Change) -> Result<Deployment, DeploymentError> {
        let (name, change) = (name.to_string(), change.clone());
        let decided = self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            let decided = change_rows(&transaction, &name, &change).await?;
            let decided = match decided {
                Ok(()) => {
                    super::notify::notify(&transaction, Changed::Deployment, &name).await?;
                    Ok(one(&transaction, &name).await?)
                }
                Err(refused) => Err(refused),
            };
            transaction.commit().await.map_err(sql)?;
            Ok(decided)
        });
        decided.map_err(DeploymentError::Storage)?
    }

    /// One transaction: every Deployment that holds the member is held `FOR UPDATE`, in name
    /// order, and loses it, as the port's contract asks of every adapter. After the deletion of
    /// the member this finds none: the deletion took it out of every Deployment in its own
    /// transaction ([`drop_member_rows`]), and an add holds the member's row `FOR KEY SHARE` and
    /// is refused once it is gone.
    fn drop_member(&self, member: &Member) -> Result<Vec<Deployment>, String> {
        let member = member.clone();
        self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            let holding: Vec<String> = match &member {
                Member::Configuration(configuration) => {
                    transaction
                        .query(
                            "SELECT name FROM deployments WHERE name IN (SELECT deployment \
                             FROM deployment_configurations WHERE configuration = $1) \
                             ORDER BY name FOR UPDATE",
                            &[configuration],
                        )
                        .await
                }
                Member::Package(id) => {
                    transaction
                        .query(
                            "SELECT name FROM deployments WHERE name IN (SELECT deployment \
                             FROM deployment_packages WHERE agent_type = $1 AND version = $2) \
                             ORDER BY name FOR UPDATE",
                            &[&id.agent_type, &id.version],
                        )
                        .await
                }
            }
            .map_err(sql)?
            .iter()
            .map(|row| row.get(0))
            .collect();
            let mut changed = Vec::new();
            for name in &holding {
                let removed = match &member {
                    Member::Configuration(configuration) => {
                        Change::RemoveConfiguration(configuration.clone())
                    }
                    Member::Package(id) => Change::RemovePackage(id.clone()),
                };
                if change_rows(&transaction, name, &removed).await?.is_ok() {
                    super::notify::notify(&transaction, Changed::Deployment, name).await?;
                    changed.push(one(&transaction, name).await?);
                }
            }
            transaction.commit().await.map_err(sql)?;
            Ok(changed)
        })
    }

    /// One transaction: the Deployment's row is held `FOR UPDATE`, which waits for every rollout
    /// that releases through it and keeps every other out until this one commits; then the stored
    /// assignments that name it are counted, and only when none does are the Deployment and its
    /// members deleted, the members by cascade.
    fn remove(&self, name: &str) -> Result<(), DeploymentError> {
        let name = name.to_string();
        let decided = self.database.run(move |pool| async move {
            let mut client = client(&pool).await?;
            let transaction = client.transaction().await.map_err(sql)?;
            let held = transaction
                .query_opt(
                    "SELECT 1 FROM deployments WHERE name = $1 FOR UPDATE",
                    &[&name],
                )
                .await
                .map_err(sql)?;
            if held.is_none() {
                transaction.commit().await.map_err(sql)?;
                return Ok(Ok(()));
            }
            let pinning: i64 = transaction
                .query_one(
                    "SELECT count(*) FROM agents WHERE deployment = $1",
                    &[&name],
                )
                .await
                .map_err(sql)?
                .get(0);
            if pinning > 0 {
                transaction.commit().await.map_err(sql)?;
                return Ok(Err(DeploymentError::Conflict(
                    fleet_server::domain::deployments::pinned(
                        &name,
                        usize::try_from(pinning).unwrap_or(usize::MAX),
                    ),
                )));
            }
            transaction
                .execute("DELETE FROM deployments WHERE name = $1", &[&name])
                .await
                .map_err(sql)?;
            super::notify::notify(&transaction, Changed::Deployment, &name).await?;
            transaction.commit().await.map_err(sql)?;
            Ok(Ok(()))
        });
        decided.map_err(DeploymentError::Storage)?
    }
}

/// Takes `member` out of every Deployment that holds it inside the transaction that deletes it,
/// which holds the member's row `FOR UPDATE`: an add that holds that row `FOR KEY SHARE` has
/// committed before this reads the member rows, and every later one finds the member gone
/// (SRV-instances-share-one-database §19).
/// The Deployments' rows are not held, so this takes no lock in the order of an add,
/// which holds the Deployment's row before the member's.
pub(super) async fn drop_member_rows(
    client: &impl GenericClient,
    member: &Member,
) -> Result<(), String> {
    let rows = match member {
        Member::Configuration(configuration) => {
            client
                .query(
                    "DELETE FROM deployment_configurations WHERE configuration = $1 \
                     RETURNING deployment",
                    &[configuration],
                )
                .await
        }
        Member::Package(id) => {
            client
                .query(
                    "DELETE FROM deployment_packages WHERE agent_type = $1 AND version = $2 \
                     RETURNING deployment",
                    &[&id.agent_type, &id.version],
                )
                .await
        }
    }
    .map_err(sql)?;
    let left: BTreeSet<String> = rows.iter().map(|row| row.get(0)).collect();
    for name in &left {
        super::notify::notify(client, Changed::Deployment, name).await?;
    }
    Ok(())
}

/// Makes `change` to the member rows of the Deployment `name` inside the caller's transaction,
/// holding its row `FOR UPDATE` first and deciding from the rows it then reads. A member it adds
/// is held `FOR KEY SHARE` until the commit, and one that is not stored is refused: its deletion
/// waits for the add, and then takes it out again ([`drop_member_rows`]). A refusal is the inner
/// error, and nothing is written.
async fn change_rows(
    client: &impl GenericClient,
    name: &str,
    change: &Change,
) -> Result<Result<(), DeploymentError>, String> {
    if client
        .query_opt(
            "SELECT 1 FROM deployments WHERE name = $1 FOR UPDATE",
            &[&name],
        )
        .await
        .map_err(sql)?
        .is_none()
    {
        return Ok(Err(DeploymentError::NotFound));
    }
    match change {
        Change::PutPackage { id, replace } => {
            if client
                .query_opt(
                    "SELECT 1 FROM packages WHERE agent_type = $1 AND version = $2 FOR KEY SHARE",
                    &[&id.agent_type, &id.version],
                )
                .await
                .map_err(sql)?
                .is_none()
            {
                return Ok(Err(no_package(id)));
            }
            let held = client
                .query_opt(
                    "SELECT version FROM deployment_packages WHERE deployment = $1 \
                     AND agent_type = $2",
                    &[&name, &id.agent_type],
                )
                .await
                .map_err(sql)?
                .map(|row| row.get::<_, String>(0));
            if let Some(held) = held.filter(|held| !replace && *held != id.version) {
                let held = PackageId::load(&id.agent_type, &held)
                    .map_err(|e| format!("deployment {name:?} in the database: {e}"))?;
                return Ok(Err(DeploymentError::TypeTaken {
                    agent_type: id.agent_type.clone(),
                    held,
                }));
            }
            // The Package ends the type's removal mark, and the removals pinned through the
            // Deployment for it (PKG-uninstall-explicit-until-put-back §7). Ended here, their rows
            // locked in the order every batch of presence locks them, and each announced to the
            // instance that holds the Agent; the trigger of migration 27 then finds none.
            let ended: Vec<String> = client
                .query(
                    "SELECT instance_uid FROM agents \
                     WHERE removal_deployment = $1 AND removal_agent_type = $2 \
                     ORDER BY instance_uid COLLATE \"C\" FOR UPDATE",
                    &[&name, &id.agent_type],
                )
                .await
                .map_err(sql)?
                .iter()
                .map(|row| row.get(0))
                .collect();
            if !ended.is_empty() {
                client
                    .execute(
                        "UPDATE agents SET removal_agent_type = NULL, removal_deployment = NULL \
                         WHERE instance_uid = ANY($1)",
                        &[&ended],
                    )
                    .await
                    .map_err(sql)?;
            }
            for uid in &ended {
                super::notify::notify(client, Changed::Assignment, uid).await?;
            }
            client
                .execute(
                    "INSERT INTO deployment_packages (deployment, agent_type, version) \
                     VALUES ($1, $2, $3) ON CONFLICT (deployment, agent_type) DO UPDATE SET \
                     version = EXCLUDED.version",
                    &[&name, &id.agent_type, &id.version],
                )
                .await
                .map_err(sql)?;
        }
        Change::RemovePackage(id) => {
            let removed = client
                .execute(
                    "DELETE FROM deployment_packages WHERE deployment = $1 AND agent_type = $2 \
                     AND version = $3",
                    &[&name, &id.agent_type, &id.version],
                )
                .await
                .map_err(sql)?;
            if removed == 0 {
                return Ok(Err(DeploymentError::NotFound));
            }
        }
        Change::UninstallPackage(agent_type) => {
            // Neither a Package of the type nor a mark already: the domain's refusal, decided
            // before anything is written (PKG-uninstall-explicit-until-put-back §3).
            let held = client
                .query_one(
                    "SELECT EXISTS (SELECT 1 FROM deployment_packages WHERE deployment = $1 \
                     AND agent_type = $2) OR EXISTS (SELECT 1 FROM deployment_removals \
                     WHERE deployment = $1 AND agent_type = $2)",
                    &[&name, agent_type],
                )
                .await
                .map_err(sql)?
                .get::<_, bool>(0);
            if !held {
                return Ok(change.apply(&mut one(client, name).await?));
            }
            client
                .execute(
                    "DELETE FROM deployment_packages WHERE deployment = $1 AND agent_type = $2",
                    &[&name, agent_type],
                )
                .await
                .map_err(sql)?;
            client
                .execute(
                    "INSERT INTO deployment_removals (deployment, agent_type) VALUES ($1, $2) \
                     ON CONFLICT DO NOTHING",
                    &[&name, agent_type],
                )
                .await
                .map_err(sql)?;
        }
        Change::PutConfiguration(configuration) => {
            if client
                .query_opt(
                    "SELECT 1 FROM configurations WHERE name = $1 FOR KEY SHARE",
                    &[configuration],
                )
                .await
                .map_err(sql)?
                .is_none()
            {
                return Ok(Err(no_configuration(configuration)));
            }
            client
                .execute(
                    "INSERT INTO deployment_configurations (deployment, configuration) \
                     VALUES ($1, $2) ON CONFLICT DO NOTHING",
                    &[&name, configuration],
                )
                .await
                .map_err(sql)?;
        }
        Change::RemoveConfiguration(configuration) => {
            let removed = client
                .execute(
                    "DELETE FROM deployment_configurations WHERE deployment = $1 \
                     AND configuration = $2",
                    &[&name, configuration],
                )
                .await
                .map_err(sql)?;
            if removed == 0 {
                return Ok(Err(not_held(name, configuration)));
            }
        }
    }
    Ok(Ok(()))
}

/// The Deployment `name` as stored, inside the caller's transaction.
async fn one(client: &impl GenericClient, name: &str) -> Result<Deployment, String> {
    read(client, Some(name))
        .await?
        .pop()
        .ok_or_else(|| format!("deployment {name:?} is not in the database"))
}

/// Every Deployment, or the one `name` names, its members read from their rows. A row that does
/// not decode — a name or Selector a write would refuse, a Package identity that is no token —
/// fails, naming it.
pub(crate) async fn read(
    client: &impl GenericClient,
    name: Option<&str>,
) -> Result<Vec<Deployment>, String> {
    let mut deployments: BTreeMap<String, Deployment> = BTreeMap::new();
    for row in client
        .query(
            "SELECT name, selector FROM deployments WHERE $1::text IS NULL OR name = $1",
            &[&name],
        )
        .await
        .map_err(sql)?
    {
        let name: String = row.get(0);
        let named = |e: String| format!("deployment {name:?} in the database: {e}");
        validate_name(&name).map_err(named)?;
        let selector: BTreeMap<String, String> =
            serde_json::from_value(row.get(1)).map_err(|e| named(format!("selector: {e}")))?;
        check_selector(&selector).map_err(named)?;
        deployments.insert(
            name.clone(),
            Deployment {
                name,
                selector,
                packages: BTreeMap::new(),
                configurations: BTreeSet::new(),
                removals: BTreeSet::new(),
            },
        );
    }
    for row in client
        .query(
            "SELECT deployment, agent_type, version FROM deployment_packages \
             WHERE $1::text IS NULL OR deployment = $1",
            &[&name],
        )
        .await
        .map_err(sql)?
    {
        let deployment: String = row.get(0);
        let named = |e: String| format!("deployment {deployment:?} in the database: {e}");
        let id = PackageId::load(row.get(1), row.get(2)).map_err(named)?;
        deployments
            .get_mut(&deployment)
            .ok_or_else(|| named("a Package of a Deployment that is not there".to_string()))?
            .packages
            .insert(id.agent_type.clone(), id);
    }
    for row in client
        .query(
            "SELECT deployment, configuration FROM deployment_configurations \
             WHERE $1::text IS NULL OR deployment = $1",
            &[&name],
        )
        .await
        .map_err(sql)?
    {
        let deployment: String = row.get(0);
        let named = |e: String| format!("deployment {deployment:?} in the database: {e}");
        let configuration: String = row.get(1);
        validate_name(&configuration)
            .map_err(|e| named(format!("configuration {configuration:?}: {e}")))?;
        deployments
            .get_mut(&deployment)
            .ok_or_else(|| named("a Configuration of a Deployment that is not there".to_string()))?
            .configurations
            .insert(configuration);
    }
    for row in client
        .query(
            "SELECT deployment, agent_type FROM deployment_removals \
             WHERE $1::text IS NULL OR deployment = $1",
            &[&name],
        )
        .await
        .map_err(sql)?
    {
        let deployment: String = row.get(0);
        let named = |e: String| format!("deployment {deployment:?} in the database: {e}");
        let agent_type: String = row.get(1);
        fleet_server::domain::packages::validate_identity_token(&agent_type, "agent type")
            .map_err(|e| named(format!("removal {agent_type:?}: {e}")))?;
        deployments
            .get_mut(&deployment)
            .ok_or_else(|| named("a removal of a Deployment that is not there".to_string()))?
            .removals
            .insert(agent_type);
    }
    Ok(deployments.into_values().collect())
}

/// Creates or replaces one Deployment whole, its members exactly `deployment`'s, inside the
/// caller's transaction — the write of an import into a database no instance serves.
pub(crate) async fn write(
    client: &impl GenericClient,
    deployment: &Deployment,
) -> Result<(), String> {
    let selector = serde_json::to_value(&deployment.selector).expect("a Selector serializes");
    client
        .execute(
            "INSERT INTO deployments (name, selector) VALUES ($1, $2) \
             ON CONFLICT (name) DO UPDATE SET selector = EXCLUDED.selector",
            &[&deployment.name, &selector],
        )
        .await
        .map_err(sql)?;
    for table in [
        "deployment_packages",
        "deployment_configurations",
        "deployment_removals",
    ] {
        client
            .execute(
                &format!("DELETE FROM {table} WHERE deployment = $1"),
                &[&deployment.name],
            )
            .await
            .map_err(sql)?;
    }
    for id in deployment.packages.values() {
        client
            .execute(
                "INSERT INTO deployment_packages (deployment, agent_type, version) \
                 VALUES ($1, $2, $3)",
                &[&deployment.name, &id.agent_type, &id.version],
            )
            .await
            .map_err(sql)?;
    }
    for configuration in &deployment.configurations {
        client
            .execute(
                "INSERT INTO deployment_configurations (deployment, configuration) \
                 VALUES ($1, $2)",
                &[&deployment.name, configuration],
            )
            .await
            .map_err(sql)?;
    }
    for agent_type in &deployment.removals {
        client
            .execute(
                "INSERT INTO deployment_removals (deployment, agent_type) VALUES ($1, $2)",
                &[&deployment.name, agent_type],
            )
            .await
            .map_err(sql)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stores::postgres::testing::TestDatabase;
    use fleet_server::stores::fs::FsDeploymentBackend;

    fn id(version: &str) -> PackageId {
        PackageId::new("otelcol", version).expect("id")
    }

    fn selector(name: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("fleet.ring".to_string(), name.to_string())])
    }

    fn deployment(name: &str, package: Option<&str>, configurations: &[&str]) -> Deployment {
        Deployment {
            name: name.to_string(),
            selector: selector(name),
            packages: package
                .map(|version| BTreeMap::from([("otelcol".to_string(), id(version))]))
                .unwrap_or_default(),
            configurations: configurations.iter().map(ToString::to_string).collect(),
            removals: BTreeSet::new(),
        }
    }

    /// Stores every Configuration and Package these tests put into a Deployment: an add refuses a
    /// member that is not stored.
    fn store_members(test: &TestDatabase) {
        test.sql(
            "INSERT INTO configurations (name, body, role, service_name) VALUES \
             ('base', '', '', 'otelcol'), ('extra', '', '', 'otelcol'), \
             ('other', '', '', 'otelcol'); \
             INSERT INTO packages (agent_type, version) VALUES ('otelcol', '1.0.0'), \
             ('otelcol', '1.2.3'), ('otelcol', '1.2.4'), ('otelcol', '1.3.0'), \
             ('otelcol', '2.0.0')",
        );
    }

    /// Writes `deployment` through the port, one member at a time.
    fn put(store: &dyn DeploymentBackend, deployment: &Deployment) {
        store
            .save(&deployment.name, &deployment.selector)
            .expect("save");
        for id in deployment.packages.values() {
            store
                .amend(
                    &deployment.name,
                    &Change::PutPackage {
                        id: id.clone(),
                        replace: false,
                    },
                )
                .expect("package");
        }
        for configuration in &deployment.configurations {
            store
                .amend(
                    &deployment.name,
                    &Change::PutConfiguration(configuration.clone()),
                )
                .expect("configuration");
        }
    }

    /// The port's contract on either store: what is written is loaded back; a save replaces the
    /// Selector and keeps the members; each change adds or removes the member it names, decided
    /// from what is stored, and answers the Deployment as stored; a dropped member leaves every
    /// Deployment that held it; and a removal tolerates absence.
    fn contract(open: &dyn Fn() -> Box<dyn DeploymentBackend>) {
        let store = open();
        assert!(store.load().expect("empty").is_empty());
        let canary = deployment("canary", Some("1.2.3"), &["base", "extra"]);
        put(&*store, &canary);
        put(&*store, &deployment("stable", None, &["base"]));
        assert_eq!(
            open().load().expect("load"),
            [canary.clone(), deployment("stable", None, &["base"])]
        );

        let moved = BTreeMap::from([("fleet.ring".to_string(), "early".to_string())]);
        let saved = store.save("canary", &moved).expect("save again");
        assert_eq!(saved.selector, moved);
        assert_eq!(saved.packages, canary.packages, "a save keeps the members");
        assert_eq!(saved.configurations, canary.configurations);
        store.save("canary", &canary.selector).expect("save back");

        let taken = store.amend(
            "canary",
            &Change::PutPackage {
                id: id("1.3.0"),
                replace: false,
            },
        );
        assert_eq!(
            taken,
            Err(DeploymentError::TypeTaken {
                agent_type: "otelcol".to_string(),
                held: id("1.2.3"),
            })
        );
        let replaced = store
            .amend(
                "canary",
                &Change::PutPackage {
                    id: id("1.3.0"),
                    replace: true,
                },
            )
            .expect("replace");
        assert_eq!(
            replaced,
            deployment("canary", Some("1.3.0"), &["base", "extra"])
        );
        assert_eq!(
            store.amend("canary", &Change::RemovePackage(id("1.2.3"))),
            Err(DeploymentError::NotFound),
            "a Package it does not hold"
        );
        assert_eq!(
            store.amend("gone", &Change::PutConfiguration("base".to_string())),
            Err(DeploymentError::NotFound),
            "a Deployment the store does not hold"
        );
        assert!(matches!(
            store.amend("stable", &Change::RemoveConfiguration("extra".to_string())),
            Err(DeploymentError::Missing(_))
        ));
        store
            .amend("canary", &Change::RemoveConfiguration("extra".to_string()))
            .expect("take one out");
        assert_eq!(
            open().load().expect("load")[0],
            deployment("canary", Some("1.3.0"), &["base"])
        );

        let mut dropped: Vec<String> = store
            .drop_member(&Member::Configuration("base".to_string()))
            .expect("drop")
            .into_iter()
            .map(|deployment| deployment.name)
            .collect();
        dropped.sort();
        assert_eq!(dropped, ["canary", "stable"]);
        assert_eq!(
            store
                .drop_member(&Member::Package(id("1.3.0")))
                .expect("drop"),
            [deployment("canary", None, &[])]
        );
        assert!(store
            .drop_member(&Member::Package(id("1.3.0")))
            .expect("dropping what nothing holds")
            .is_empty());

        store.remove("canary").expect("remove");
        store.remove("canary").expect("removing the absent is fine");
        assert_eq!(
            open().load().expect("load"),
            [deployment("stable", None, &[])]
        );
    }

    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn the_deployment_port_contract_holds_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        contract(&|| Box::new(FsDeploymentBackend::open(dir.path()).expect("open")));
    }

    /// Verifies: SRV-state-stores-contract-pair, SRV-instances-share-one-database
    #[test]
    fn the_deployment_port_contract_holds_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        store_members(&test);
        contract(&|| Box::new(PgDeploymentBackend::new(database.clone())));
    }

    /// The removal mark on either store (PKG-uninstall-explicit-until-put-back §3 and §7):
    /// uninstalling a type takes its Package out and marks the type, read back by a store opened
    /// anew; marking it again is the request arriving twice; a type with neither a Package nor a
    /// mark is refused and nothing is written; a save keeps the mark; and a Package of the type
    /// ends it.
    fn removal_contract(open: &dyn Fn() -> Box<dyn DeploymentBackend>) {
        let store = open();
        put(&*store, &deployment("canary", Some("1.2.3"), &["base"]));
        let marked = store
            .amend("canary", &Change::UninstallPackage("otelcol".to_string()))
            .expect("uninstall");
        let mut expected = deployment("canary", None, &["base"]);
        expected.removals.insert("otelcol".to_string());
        assert_eq!(marked, expected);
        assert_eq!(open().load().expect("load"), [expected.clone()]);
        assert_eq!(
            store.amend("canary", &Change::UninstallPackage("otelcol".to_string())),
            Ok(expected.clone()),
            "the request arriving twice"
        );
        assert!(matches!(
            store.amend("canary", &Change::UninstallPackage("nginx".to_string())),
            Err(DeploymentError::Missing(_))
        ));
        assert_eq!(
            store.amend("gone", &Change::UninstallPackage("otelcol".to_string())),
            Err(DeploymentError::NotFound)
        );
        assert_eq!(
            open().load().expect("load"),
            [expected.clone()],
            "nothing written"
        );
        assert_eq!(
            store.save("canary", &expected.selector).expect("save"),
            expected,
            "a save keeps the mark"
        );
        let again = store
            .amend(
                "canary",
                &Change::PutPackage {
                    id: id("2.0.0"),
                    replace: false,
                },
            )
            .expect("assign again");
        assert_eq!(again, deployment("canary", Some("2.0.0"), &["base"]));
        assert_eq!(open().load().expect("load"), [again]);
    }

    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn the_removal_mark_holds_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        removal_contract(&|| Box::new(FsDeploymentBackend::open(dir.path()).expect("open")));
    }

    /// Verifies: PKG-uninstall-explicit-until-put-back
    #[test]
    fn the_removal_mark_holds_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        store_members(&test);
        removal_contract(&|| Box::new(PgDeploymentBackend::new(database.clone())));
    }

    /// A stored Deployment is loaded by the rules it was written by (SRV-state-stores-contract-pair §6). A
    /// Package reference with a field no write puts there is refused. A second Package of one
    /// Agent type is refused in the words the write refuses it with, rather than loaded with the
    /// last one kept. Each refusal names the file.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_stored_deployment_is_held_to_the_write_rules_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        let store = FsDeploymentBackend::open(dir.path()).expect("open");
        store
            .put(&deployment("stable", Some("1.2.3"), &[]))
            .expect("put");
        let write = store
            .amend(
                "stable",
                &Change::PutPackage {
                    id: id("1.3.0"),
                    replace: false,
                },
            )
            .expect_err("the write refuses a second Package of the type")
            .to_string();
        let file = dir.path().join("deployments/stable.json");
        let written = std::fs::read(&file).expect("read");
        let plant = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut meta: serde_json::Value = serde_json::from_slice(&written).expect("json");
            change(&mut meta["packages"]);
            std::fs::write(&file, meta.to_string()).expect("write");
            store.load().map(|_| ()).expect_err("refused")
        };

        let unknown = plant(&|packages| packages[0]["extra"] = 1.into());
        assert!(unknown.contains("stable.json"), "{unknown}");
        assert!(unknown.contains("unknown field `extra`"), "{unknown}");
        let second = plant(&|packages| {
            packages
                .as_array_mut()
                .expect("packages")
                .push(serde_json::json!({"agent_type": "otelcol", "version": "1.3.0"}));
        });
        assert!(second.contains("stable.json"), "{second}");
        assert!(second.ends_with(&write), "{second}");
    }

    /// The database cannot hold what the filesystem test plants: a Package of a Deployment is a
    /// row of two columns keyed by its Agent type, so a second of one type is refused by the
    /// database itself, and no field beside the two has a place.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_second_package_of_one_agent_type_cannot_be_stored_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        store_members(&test);
        put(
            &PgDeploymentBackend::new(database.clone()),
            &deployment("stable", Some("1.2.3"), &[]),
        );
        let planted = database.run(|pool| async move {
            client(&pool)
                .await?
                .execute(
                    "INSERT INTO deployment_packages (deployment, agent_type, version) \
                     VALUES ('stable', 'otelcol', '1.3.0')",
                    &[],
                )
                .await
                .map_err(sql)
        });
        let err = planted.expect_err("refused by the database");
        assert!(err.contains("(23505)"), "a unique violation: {err}");
    }

    /// A Deployment created with its member through another instance between the statements of
    /// `load` is read whole or not at all: the members are read in the snapshot the Deployments
    /// were, so none names a Deployment the read did not see, and the load does not fail.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn a_deployment_committed_between_the_reads_of_load_is_read_whole_or_not_at_all() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let backend = PgDeploymentBackend::new(test.open());
        let gate = test.hold_reads(
            "deployment_packages",
            "INSERT INTO deployments (name, selector) \
             VALUES ('late', '{\"channel\": \"late\"}'); \
             INSERT INTO deployment_packages (deployment, agent_type, version) \
             VALUES ('late', 'otelcol', '1.2.3')",
        );
        std::thread::scope(|scope| {
            let loading = scope.spawn(|| backend.load());
            // timed: the deadline of the poll for the lock wait
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while test
                .sessions("wait_event_type = 'Lock' AND query LIKE 'SELECT%deployment_packages%'")
                == 0
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "load never waited for the members"
                );
                // timed: the poll for the lock wait
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            gate.open();
            let loaded = loading.join().expect("load").expect("one committed state");
            assert!(
                loaded.iter().all(|deployment| deployment.name != "late"),
                "the Deployment committed after the snapshot is not read"
            );
        });
    }

    /// A save or a change that fails leaves the Deployment as it was, on either store. `refuse`
    /// makes every write of `canary` fail; `mend` takes that away.
    fn fails_part_way(store: &dyn DeploymentBackend, refuse: &dyn Fn(), mend: &dyn Fn()) {
        let before = deployment("canary", Some("1.2.3"), &["base"]);
        put(store, &before);
        refuse();
        store
            .save("canary", &selector("early"))
            .expect_err("the save is refused");
        store
            .amend(
                "canary",
                &Change::PutPackage {
                    id: id("1.3.0"),
                    replace: true,
                },
            )
            .expect_err("the change is refused");
        store
            .amend("canary", &Change::PutConfiguration("extra".to_string()))
            .expect_err("the change is refused");
        mend();
        assert_eq!(store.load().expect("load"), [before]);
    }

    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_write_that_fails_leaves_the_deployment_as_it_was_on_the_filesystem() {
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("deployments/canary.json");
        fails_part_way(
            &FsDeploymentBackend::open(dir.path()).expect("open"),
            &|| fleet_server::stores::fs::testing::refuse(&file),
            &|| fleet_server::stores::fs::testing::mend(&file),
        );
    }

    /// Each write of `canary`'s row and of its member rows is refused: a replacing Package
    /// removes the old row before its insert is refused, and the whole change is refused with it.
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_write_that_fails_leaves_the_deployment_as_it_was_on_postgres() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let tables = [
            ("deployments", "NEW.name = 'canary'"),
            ("deployment_packages", "NEW.deployment = 'canary'"),
            ("deployment_configurations", "NEW.deployment = 'canary'"),
        ];
        let database = test.open();
        store_members(&test);
        fails_part_way(
            &PgDeploymentBackend::new(database),
            &|| {
                for (table, condition) in tables {
                    test.refuse(table, condition);
                }
            },
            &|| {
                for (table, _) in tables {
                    test.mend(table);
                }
            },
        );
    }

    /// Migration 5 moves the members out of the Deployments' columns into rows of their own, and
    /// the Deployments load as the release before left them.
    /// Verifies: SRV-instances-share-one-database
    #[test]
    fn the_members_move_out_of_the_deployments_columns() {
        use crate::stores::postgres::schema::{MIGRATIONS, SCHEMA_TABLE};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        // The database as the release before the member rows left it.
        test.with_the_contract_pair();
        test.sql(&format!(
            "DROP TABLE deployment_packages; DROP TABLE deployment_configurations; \
             DELETE FROM {SCHEMA_TABLE} WHERE version = 5; \
             INSERT INTO deployments VALUES \
             ('canary', '{{\"fleet.ring\":\"canary\"}}', \
              '[{{\"agent_type\":\"otelcol\",\"version\":\"1.2.3\"}}]', '{{base,extra}}'), \
             ('stable', '{{\"fleet.ring\":\"stable\"}}', '[]', '{{}}')"
        ));
        assert_eq!(
            database.apply_schema(MIGRATIONS).expect("migrate").versions,
            [5]
        );
        assert_eq!(
            PgDeploymentBackend::new(database.clone())
                .load()
                .expect("load"),
            [
                deployment("canary", Some("1.2.3"), &["base", "extra"]),
                deployment("stable", None, &[])
            ]
        );
    }

    /// Two instances that each add a Package of one Agent type to one Deployment at once, neither
    /// replacing, add one: the other is refused with the type taken, naming the Package that won.
    /// The first is held at a gate in the database between its read of the held type and its
    /// write, so the second runs exactly then; the gate opens once the second waits for the
    /// Deployment's row, or has reached the gate itself, which only an amendment that took no hold
    /// does.
    /// Verifies: SRV-instances-share-one-database, PKG-signed-packages-and-delivery
    #[test]
    fn two_packages_of_one_type_added_at_once_add_one() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        store_members(&test);
        PgDeploymentBackend::new(database.clone())
            .save("stable", &selector("stable"))
            .expect("save");
        test.sql(
            "CREATE TABLE fleet_test_gate (open boolean NOT NULL); \
             INSERT INTO fleet_test_gate VALUES (false); \
             CREATE FUNCTION fleet_test_wait() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN \
             WHILE NOT (SELECT open FROM fleet_test_gate) LOOP PERFORM pg_sleep(0.01); \
             END LOOP; RETURN NEW; END $$; \
             CREATE TRIGGER fleet_test_wait BEFORE INSERT ON deployment_packages \
             FOR EACH ROW EXECUTE FUNCTION fleet_test_wait();",
        );
        let at_gate = || {
            test.sessions(
                "wait_event = 'PgSleep' AND query LIKE 'INSERT INTO deployment_packages%'",
            )
        };
        let until = |what: &str, done: &dyn Fn() -> bool| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
            while !done() {
                assert!(std::time::Instant::now() < deadline, "{what}");
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        };
        let add = |version: &str| {
            let (database, id) = (database.clone(), id(version));
            std::thread::spawn(move || {
                PgDeploymentBackend::new(database)
                    .amend("stable", &Change::PutPackage { id, replace: false })
            })
        };

        let first = add("1.0.0");
        until("the first reaches the gate", &|| at_gate() == 1);
        let second = add("2.0.0");
        until("the second waits for the row, or reaches the gate", &|| {
            at_gate() == 2
                || test.sessions(
                    "wait_event_type = 'Lock' AND query LIKE \
                     'SELECT 1 FROM deployments WHERE name = $1 FOR UPDATE'",
                ) == 1
        });
        test.sql("UPDATE fleet_test_gate SET open = true");
        let first = first.join().expect("the first's thread");
        let second = second.join().expect("the second's thread");
        assert_eq!(
            first.expect("the first adds its Package").packages["otelcol"],
            id("1.0.0")
        );
        assert_eq!(
            second,
            Err(DeploymentError::TypeTaken {
                agent_type: "otelcol".to_string(),
                held: id("1.0.0"),
            }),
            "the second is refused, naming the first"
        );
        assert_eq!(
            test.rows("SELECT version FROM deployment_packages"),
            [[Some("1.0.0".to_string())]]
        );
    }

    /// The deletion of a Configuration or a Package takes it out of every Deployment that holds it
    /// in the transaction that deletes it: nothing the fleet does after, which a crash would cut
    /// off, is needed for no Deployment to name it.
    /// Verifies: SRV-instances-share-one-database, SRV-deployments-and-pinned-rollouts
    #[test]
    fn a_deleted_member_leaves_every_deployment_in_the_transaction_that_deletes_it() {
        use fleet_server::domain::configs::{ConfigBackend as _, Removal};
        use fleet_server::domain::packages::PackageBackend as _;
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        store_members(&test);
        let store = PgDeploymentBackend::new(database.clone());
        put(
            &store,
            &deployment("canary", Some("1.2.3"), &["base", "extra"]),
        );
        put(&store, &deployment("stable", Some("1.2.3"), &["base"]));

        assert_eq!(
            crate::stores::postgres::configs::PgConfigBackend::new(database.clone()).remove("base"),
            Ok(Removal::Removed)
        );
        crate::stores::postgres::packages::PgPackageBackend::new(database)
            .remove(&id("1.2.3"))
            .expect("the Package is deleted");
        assert_eq!(
            store.load().expect("load"),
            [
                deployment("canary", None, &["extra"]),
                deployment("stable", None, &[])
            ]
        );
    }

    /// A row that does not decode fails the load naming it (SRV-state-stores-contract-pair §6).
    /// Verifies: SRV-state-stores-contract-pair
    #[test]
    fn a_deployment_row_that_does_not_decode_fails_the_load_naming_it() {
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let store = PgDeploymentBackend::new(test.open());
        test.sql(
            "INSERT INTO deployments VALUES ('aimless', '{}'), \
             ('odd', '{\"a\":\"b\"}'); \
             INSERT INTO deployment_packages VALUES ('odd', 'otelcol', '')",
        );
        let err = store.load().expect_err("an empty Selector");
        assert!(err.contains("\"aimless\""), "{err}");
        test.sql("DELETE FROM deployments WHERE name = 'aimless'");
        let err = store.load().expect_err("a reference without a version");
        assert!(err.contains("\"odd\""), "{err}");
    }

    /// A deletion of a Deployment through B while a rollout through A that releases through it
    /// has not yet committed waits for the rollout, and then refuses it from the assignment the
    /// rollout stored: the rollout holds the Deployment's row until it commits.
    /// Verifies: SRV-instances-share-one-database, SRV-deployments-and-pinned-rollouts
    #[test]
    fn a_deletion_waits_for_a_rollout_through_the_deployment_and_is_refused() {
        use crate::stores::postgres::agents::PgAgentStore;
        use fleet_server::domain::agent_store::{tests::record, AgentStore as _};
        let Some(test) = TestDatabase::named() else {
            return;
        };
        let database = test.open();
        let (agents, b) = (
            PgAgentStore::new(database.clone()),
            PgDeploymentBackend::new(database),
        );
        put(&b, &deployment("stable", None, &[]));
        let uid = hivevm_opamp::uid::InstanceUid::default();
        let mut reported = record();
        reported.assignment = None;
        agents.put(&uid, &reported).expect("report");
        let key = 0x19_0003;
        let gate = test.hold_assignment_writes(key);
        let mut released = record();
        if let Some(assignment) = released.assignment.as_mut() {
            assignment.package = None;
            assignment.configurations.clear();
        }
        let rollout = std::thread::spawn(move || agents.release(&[], &[(uid, released)]));
        // A has written the assignment, and waits at the gate with its transaction open.
        let a_pid = test.once(&format!(
            "SELECT pid::text FROM pg_locks WHERE locktype = 'advisory' AND NOT granted \
             AND objid::text = '{key}'"
        ));
        let deletion = std::thread::spawn(move || b.remove("stable"));
        test.once(&format!(
            "SELECT pid::text FROM pg_stat_activity WHERE {a_pid} = ANY(pg_blocking_pids(pid))"
        ));
        gate.open();
        assert_eq!(rollout.join().expect("A").map(|wrote| wrote.len()), Ok(1));
        assert_eq!(
            deletion.join().expect("B"),
            Err(DeploymentError::Conflict(
                fleet_server::domain::deployments::pinned("stable", 1)
            ))
        );
        assert_eq!(
            test.rows("SELECT name FROM deployments"),
            [[Some("stable".to_string())]]
        );
    }
}
