//! What the list and the view of an Agent read from PostgreSQL.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use fleet_server::fleet::fixtures::*;
use fleet_server::fleet::{AgentQuery, AppState};
use fleet_server::trust::revocation::Revocations;
use hivevm_opamp::proto::AgentDescription;
use hivevm_opamp::uid::InstanceUid;
use prost::Message as _;

use super::{delivering_on, on_postgres, released_through};

/// The list of Agents on PostgreSQL, read through the port's `query_page`, answers what the
/// filesystem store answers; a row the release before wrote, without its derived columns, is
/// derived again before it is read; and a label set on a Client Agent writes that one row and
/// narrows a Selector to the Agents that inherit it.
/// Verifies: API-lists-paged-by-cursor
#[test]
fn the_list_of_agents_filters_sorts_and_pages_alike_on_postgres() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let now = Arc::new(AtomicU64::new(1_000_000_000));
    let revocations = Revocations::open(
        Box::new(fleet_server::stores::postgres::PgLedgerStore::new(
            database.clone(),
        )),
        Arc::new(fleet_server::clock::SystemClock),
        Vec::new(),
    )
    .expect("revocations");
    let state = AppState::with_stores(
        Box::new(
            fleet_server::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
        ),
        Box::new(fleet_server::stores::postgres::PgConfigBackend::new(
            database.clone(),
        )),
        Box::new(Manual(now.clone())),
    )
    .expect("state")
    .with_revocations(Some(Arc::new(revocations)));
    listed_fleet(&state, &now);
    assert_eq!(
        test.once(&format!(
            "SELECT count(*)::text FROM agents WHERE derived_from IS DISTINCT FROM {}",
            fleet_server::stores::postgres::testing::STAMP
        )),
        "0",
        "every write wrote the derived columns with the record"
    );
    the_list_answers(&state);

    // As a Server of 0.8.0 leaves a row: its derived columns as they were, or none at all.
    test.sql("UPDATE agents SET derived_from = NULL, display_name = '', search_text = '', reported = '{}', machine = '', client_agent = false");
    let changed = AgentDescription {
        identifying_attributes: vec![hivevm_opamp::attributes::string_attr(
            "service.name",
            "otelcol",
        )],
        non_identifying_attributes: vec![
            hivevm_opamp::attributes::string_attr("service.instance.name", "web-2"),
            hivevm_opamp::attributes::string_attr("env", "staging"),
            hivevm_opamp::attributes::string_attr("fresh", "yes"),
        ],
    };
    test.sql(&format!(
        "UPDATE agents SET description = '\\x{}'::bytea WHERE instance_uid = '{A2}'",
        hex::encode(changed.encode_to_vec())
    ));
    assert!(
        state
            .reported_values()
            .expect("values")
            .pairs
            .contains(&"env=staging".to_string()),
        "the values the release before wrote are derived before they are read"
    );
    let staging = fleet_server::domain::listing::AgentFilter {
        selector: BTreeMap::from([("env".to_string(), "staging".to_string())]),
        ..fleet_server::domain::listing::AgentFilter::default()
    };
    assert_eq!(
        listed(
            &state,
            staging,
            fleet_server::domain::listing::AgentSort::Name,
            false
        ),
        [A2],
        "what the release before wrote is read as its record says"
    );
    test.sql(&format!(
        "UPDATE agents SET description = '\\x{}'::bytea WHERE instance_uid = '{A2}'",
        hex::encode(
            AgentDescription {
                identifying_attributes: vec![hivevm_opamp::attributes::string_attr(
                    "service.name",
                    "otelcol"
                )],
                non_identifying_attributes: vec![
                    hivevm_opamp::attributes::string_attr("service.instance.name", "web-2"),
                    hivevm_opamp::attributes::string_attr("env", "prod"),
                    hivevm_opamp::attributes::string_attr("fresh", "yes"),
                ],
            }
            .encode_to_vec()
        )
    ));
    the_list_answers(&state);

    // A display name the database sorts by that its record would derive otherwise, as a row
    // written while the derivation changed: the cursor continues after the value sorted by,
    // so one Agent a page still shows each Agent once.
    test.sql(&format!(
        "UPDATE agents SET display_name = 'b' WHERE instance_uid = '{C1}'"
    ));
    let mut query = AgentQuery {
        limit: 1,
        ..AgentQuery::default()
    };
    let mut seen = Vec::new();
    loop {
        let page = state.list_agents(&query).expect("a page");
        seen.extend(page.agents.iter().map(|view| view.instance_uid.clone()));
        match page.next {
            Some(next) => query.after = Some(next),
            None => break,
        }
    }
    assert_eq!(
        seen,
        [C1, B1, CB, B2, A1, A2].map(|uid| uid.to_string()),
        "by the name stored: b, db-1, fleet-agent, otelcol, web-1, web-2"
    );

    // The read of the Agents behind a Gateway reads no derived column, so it derives none.
    test.sql("UPDATE agents SET derived_from = NULL");
    let behind = arrived_over(&state, "gw").expect("behind the Gateway");
    let mut behind: Vec<InstanceUid> = behind.into_keys().collect();
    behind.sort_by_key(|uid| uid.0);
    assert_eq!(behind, [CB, B1, B2]);
    assert_eq!(
        test.once("SELECT count(*)::text FROM agents WHERE derived_from IS NOT NULL"),
        "0",
        "nothing was derived again"
    );
    state
        .list_agents(&AgentQuery {
            limit: 1,
            ..AgentQuery::default()
        })
        .expect("a list derives them");

    let written = |uid: &InstanceUid| {
        test.once(&format!(
            "SELECT xmin::text FROM agents WHERE instance_uid = '{uid}'"
        ))
    };
    let before = written(&A1);
    label(&state, &C1, &[("ring", "mid")]);
    let mid = fleet_server::domain::listing::AgentFilter {
        selector: BTreeMap::from([("ring".to_string(), "mid".to_string())]),
        ..fleet_server::domain::listing::AgentFilter::default()
    };
    let mut found = listed(
        &state,
        mid,
        fleet_server::domain::listing::AgentSort::Name,
        false,
    );
    found.sort_by_key(|uid| uid.0);
    assert_eq!(found, [C1, A1]);
    assert_eq!(
        written(&A1),
        before,
        "no row but the Client Agent's was written"
    );
}

/// On PostgreSQL an Agent's view and a rollout to it read the Agent and the Agents bound to its
/// Host, not the whole fleet, and the view inherits the labels of its Client Agent, which this
/// instance does not hold either.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn an_agents_view_and_a_rollout_to_it_read_its_host_and_not_the_fleet() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let a = on_postgres(
        &database,
        Box::new(
            fleet_server::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
        ),
    );
    let (client, agent, other) = (
        InstanceUid([0x91; 16]),
        InstanceUid([0x92; 16]),
        InstanceUid([0x93; 16]),
    );
    let subject = fleet_server::trust::revocation::SubjectValues::default;
    report_over(
        &a,
        "h1",
        subject(),
        client,
        &[("supervisor.kind.collector", "true")],
    );
    report_over(&a, "h1", subject(), agent, &[]);
    report_over(&a, "h2", subject(), other, &[]);
    label(&a, &client, &[("ring", "early")]);

    let hooked = Hooked::new(Box::new(
        fleet_server::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
    ));
    let whole = hooked.whole_queries.clone();
    let dir = tempfile::tempdir().expect("blobs");
    let b = delivering_on(&database, Box::new(hooked), dir.path());
    aim_at_the_early_ring(&b);
    let view = b.agent_view(&agent).expect("read").expect("known");
    assert_eq!(
        view.inherited_labels.get("ring").map(String::as_str),
        Some("early")
    );
    assert_eq!(view.client_agent, client.to_string());
    assert!(b
        .agent_view(&InstanceUid([0x94; 16]))
        .expect("read")
        .is_none());
    assert!(
        b.rollout_to_agent(&agent, None).is_ok(),
        "the Deployment aimed at the inherited label releases to it"
    );
    assert_eq!(
        released_through(&database, &agent).as_deref(),
        Some("early")
    );
    assert_eq!(
        whole.load(Ordering::SeqCst),
        0,
        "no read of the whole fleet"
    );
    assert!(b.snapshot().is_empty());
}
