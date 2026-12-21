//! What a package download through a Gateway reads from PostgreSQL.

use std::collections::BTreeMap;
use std::sync::atomic::Ordering;

use fleet_server::domain::agent_store::AgentStore;
use fleet_server::domain::packages::{PackageId, Platform};
use fleet_server::fleet::fixtures::*;
use hivevm_opamp::uid::InstanceUid;

use super::delivering_on;

/// On PostgreSQL the check of a Gateway's package download, and the view of an Agent behind
/// it, read the Agents that arrived over the Gateway's Host through the port's `query_page`,
/// not the whole fleet, and still find the Client Agent behind the Gateway whose labels the
/// Agent inherits.
/// Verifies: API-lists-paged-by-cursor, PKG-signed-packages-and-delivery
#[test]
fn a_gateways_download_and_an_agent_behind_it_read_the_gateways_agents_and_not_the_fleet() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let dir = tempfile::tempdir().expect("blobs");
    let a = delivering_on(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::open(database.clone()).expect("open")),
        dir.path(),
    );
    let (client, agent, other) = (
        InstanceUid([0xb1; 16]),
        InstanceUid([0xb2; 16]),
        InstanceUid([0xb3; 16]),
    );
    let none = fleet_server::trust::revocation::SubjectValues::default;
    let takes = hivevm_opamp::proto::AgentCapabilities::ReportsStatus as u64
        | hivevm_opamp::proto::AgentCapabilities::AcceptsPackages as u64
        | hivevm_opamp::proto::AgentCapabilities::ReportsPackageStatuses as u64;
    report_listed(
        &a,
        "gw",
        none(),
        client,
        1,
        takes,
        &[("service.name", "fleet-agent")],
        &[("supervisor.kind.otelcol", "true"), ("host.name", "m1")],
    );
    assert_eq!(a.set_gateway("gw", true), Ok(true));
    report_listed(
        &a,
        "gw",
        none(),
        agent,
        1,
        takes,
        &[("service.name", "otelcol")],
        &[
            ("os.type", "linux"),
            ("host.arch", "amd64"),
            ("host.name", "m1"),
        ],
    );
    report_listed(
        &a,
        "h2",
        none(),
        other,
        1,
        takes,
        &[("service.name", "otelcol")],
        &[("os.type", "linux"), ("host.arch", "amd64")],
    );
    label(&a, &client, &[("ring", "early")]);
    let id = PackageId::new("otelcol", "1.0.0").expect("id");
    let linux = Platform::new("linux", "amd64").expect("platform");
    a.create_package_set(&id).expect("set");
    a.put_package_entry(&id, &linux, &mut &b"v1"[..])
        .expect("entry");
    a.put_package_entry_signature(&id, &linux, vec![1; 64])
        .expect("signature");
    a.deployment_store()
        .expect("deployments")
        .put(
            "early",
            BTreeMap::from([("ring".to_string(), "early".to_string())]),
        )
        .expect("deployment");
    a.put_deployment_package("early", &id, true)
        .expect("hold it");
    assert_eq!(
        a.rollout_deployment("early").expect("rollout"),
        1,
        "the inheriting Agent"
    );

    let hooked = Hooked::new(Box::new(
        crate::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
    ));
    let whole = hooked.whole_queries.clone();
    let b = delivering_on(&database, Box::new(hooked), dir.path());
    assert!(
        b.offers_artifact("gw", &id, &linux),
        "the Gateway fetches what its Agent was released"
    );
    assert!(
        !b.offers_artifact("h2", &id, &linux),
        "nothing was released over h2"
    );
    let view = b.agent_view(&agent).expect("read").expect("known");
    assert_eq!(
        view.inherited_labels.get("ring").map(String::as_str),
        Some("early")
    );
    assert_eq!(view.client_agent, client.to_string());
    assert_eq!(
        whole.load(Ordering::SeqCst),
        0,
        "no read of the whole fleet"
    );
}

/// On PostgreSQL a Package put back into a channel ends the removal a press pinned through it at
/// once, in the store and in what the instance that put it back holds of its Agents, which hears
/// no announcement of its own, and in what an instance holds once a release before put it back
/// and announced the Deployment: no host deletes what the operator put back, whichever release
/// presses next.
/// Verifies: PKG-uninstall-on-explicit-removal, PKG-put-back-ends-pinned-removal
#[test]
fn a_package_put_back_ends_the_pinned_removal_on_the_instance_that_holds_the_agent() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let dir = tempfile::tempdir().expect("blobs");
    let a = delivering_on(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::open(database.clone()).expect("open")),
        dir.path(),
    );
    let agent = InstanceUid([0xc1; 16]);
    let takes = hivevm_opamp::proto::AgentCapabilities::ReportsStatus as u64
        | hivevm_opamp::proto::AgentCapabilities::AcceptsPackages as u64
        | hivevm_opamp::proto::AgentCapabilities::ReportsPackageStatuses as u64;
    report_listed(
        &a,
        "h1",
        fleet_server::trust::revocation::SubjectValues::default(),
        agent,
        1,
        takes,
        &[("service.name", "otelcol")],
        &[("os.type", "linux"), ("host.arch", "amd64")],
    );
    label(&a, &agent, &[("ring", "early")]);
    let id = PackageId::new("otelcol", "1.0.0").expect("id");
    let linux = Platform::new("linux", "amd64").expect("platform");
    a.create_package_set(&id).expect("set");
    a.put_package_entry(&id, &linux, &mut &b"v1"[..])
        .expect("entry");
    a.put_package_entry_signature(&id, &linux, vec![1; 64])
        .expect("signature");
    a.deployment_store()
        .expect("deployments")
        .put(
            "early",
            BTreeMap::from([("ring".to_string(), "early".to_string())]),
        )
        .expect("deployment");
    a.put_deployment_package("early", &id, true)
        .expect("hold it");
    assert_eq!(a.rollout_deployment("early").expect("rollout"), 1);
    a.uninstall_deployment_package("early", "otelcol")
        .expect("uninstall");
    assert_eq!(a.rollout_deployment("early").expect("press"), 1);
    let removal = || {
        in_memory(&a, &agent, |record| {
            record
                .assignment
                .as_ref()
                .and_then(|assignment| assignment.removal.clone())
        })
        .expect("held")
    };
    assert_eq!(removal(), Some("otelcol".to_string()), "the press pins it");

    a.put_deployment_package("early", &id, false)
        .expect("put back");
    assert_eq!(removal(), None, "held");
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone())
        .get(&agent)
        .expect("read")
        .and_then(|stored| stored.assignment)
        .expect("assigned");
    assert_eq!(stored.removal, None, "stored");
    assert_eq!(
        stored.deployment, "early",
        "the rest of the assignment kept"
    );

    // Pinned again, and put back by a release before, which names no removal and announces only
    // the Deployment: the trigger ends it in the store, and the notice has the instance that holds
    // the Agent read it again.
    a.uninstall_deployment_package("early", "otelcol")
        .expect("uninstall again");
    assert_eq!(a.rollout_deployment("early").expect("press"), 1);
    assert_eq!(removal(), Some("otelcol".to_string()), "pinned again");
    test.sql(
        "INSERT INTO deployment_packages (deployment, agent_type, version) \
         VALUES ('early', 'otelcol', '1.0.0')",
    );
    a.reload_catalogue(false, true, false).expect("read again");
    crate::instance::take_up_held_for(
        &a,
        &[crate::stores::postgres::Heard::Notified(
            crate::stores::postgres::Notice::new(
                fleet_server::domain::changed::Changed::Deployment,
                "early",
            ),
        )],
    )
    .expect("taken up");
    assert_eq!(removal(), None, "held, after a release before put it back");
}
