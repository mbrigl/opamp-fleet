//! How the fleet takes reports and forgets Agents on PostgreSQL.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use fleet_server::domain::agent_store::{AgentStore, Assignment, Transport};
use fleet_server::domain::configs::ConfigBackend;
use fleet_server::domain::deployments::DeploymentError;
use fleet_server::fleet::fixtures::*;
use fleet_server::fleet::{AgentView, AppState};
use fleet_server::trust::revocation::Revocations;
use hivevm_opamp::proto::AgentToServerFlags;
use hivevm_opamp::uid::InstanceUid;

use super::{delivering_on, on_postgres, released_through};

/// An Agent bound to a direct Host that reports over a Gateway since is placed by the Gateway
/// it arrived over: the list, its view and a rollout to it all inherit the labels of the
/// Client Agent behind that Gateway.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
#[test]
fn an_agent_bound_to_a_direct_host_and_arriving_over_a_gateway_is_placed_by_the_gateway() {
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
    let (gateway, client, agent) = (
        InstanceUid([0xa1; 16]),
        InstanceUid([0xa2; 16]),
        InstanceUid([0xa3; 16]),
    );
    let subject = fleet_server::trust::revocation::SubjectValues::default;
    report_over(&a, "g", subject(), gateway, &[]);
    assert_eq!(a.set_gateway("g", true), Ok(true));
    report_over(&a, "h1", subject(), agent, &[]);
    report_over(
        &a,
        "g",
        subject(),
        client,
        &[("supervisor.kind.collector", "true"), ("host.name", "m1")],
    );
    report_over(&a, "g", subject(), agent, &[("host.name", "m1")]);
    label(&a, &client, &[("ring", "early")]);

    let dir = tempfile::tempdir().expect("blobs");
    let b = delivering_on(
        &database,
        Box::new(
            fleet_server::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
        ),
        dir.path(),
    );
    aim_at_the_early_ring(&b);
    let inherited = |view: &AgentView| (view.inherited_labels.clone(), view.client_agent.clone());
    let expected = (
        BTreeMap::from([("ring".to_string(), "early".to_string())]),
        client.to_string(),
    );
    let listed = b
        .fleet_view()
        .expect("fleet")
        .into_iter()
        .find(|view| view.instance_uid == agent.to_string())
        .expect("listed");
    assert_eq!(inherited(&listed), expected, "the list");
    let viewed = b.agent_view(&agent).expect("read").expect("known");
    assert_eq!(inherited(&viewed), expected, "its view");
    assert!(b.rollout_to_agent(&agent, None).is_ok(), "a rollout to it");
    assert_eq!(
        released_through(&database, &agent).as_deref(),
        Some("early")
    );
}

/// A record that does not decode, which every read that meets it fails, can still be
/// forgotten through an instance that does not hold it, and is gone after, with what its
/// assignment pinned: the Deployment it was released through may be deleted then.
/// Verifies: SRV-state-stores-contract-pair, SRV-fleet-record-agents-hosts
#[test]
fn a_record_that_does_not_decode_can_be_forgotten() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    // The Deployment its assignment names is stored, so the store's own count decides.
    test.sql(
        "INSERT INTO deployments (name, selector) \
         VALUES ('stable', '{\"channel\": \"stable\"}')",
    );
    let uid = InstanceUid([0x84; 16]);
    fleet_server::stores::postgres::PgAgentStore::new(database.clone())
        .put(&uid, &fleet_server::domain::agent_store::tests::record())
        .expect("put");
    test.sql("UPDATE agents SET health = '\\xff'::bytea");
    let dir = tempfile::tempdir().expect("blobs");
    let state = delivering_on(
        &database,
        Box::new(
            fleet_server::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
        ),
        dir.path(),
    );
    assert!(
        matches!(
            state.delete_deployment("stable"),
            Err(DeploymentError::Conflict(_))
        ),
        "its assignment pins the Deployment"
    );
    assert!(state.fleet_view().is_err(), "the fleet cannot be read");
    assert!(
        state.forget_agent(&uid).is_ok(),
        "it is forgotten all the same"
    );
    // Before any read of the fleet, which would take up its absence.
    assert!(
        state.delete_deployment("stable").is_ok(),
        "and pins nothing any more"
    );
    assert!(state.fleet_view().expect("readable again").is_empty());
}

/// Forgetting an Agent this instance on PostgreSQL does not hold collects the revision only its
/// assignment pinned, as forgetting one it holds does.
/// Verifies: SRV-deployments-and-pinned-rollouts, SRV-state-stores-contract-pair
#[test]
fn forgetting_an_agent_held_nowhere_collects_the_revision_only_it_pinned() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    // A rollout releases through a stored Deployment.
    test.store_deployments(&["stable"]);
    let body = |text: &str| fleet_server::domain::configs::Revision {
        body: text.to_string(),
        role: String::new(),
        service_name: "otelcol".to_string(),
    };
    let (pinned, saved) = (body("v1\n"), body("v2\n"));
    let hash = fleet_server::domain::configs::revision_hash(&pinned);
    let configs = fleet_server::stores::postgres::PgConfigBackend::new(database.clone());
    configs.save("base", &pinned).expect("save");
    let uid = InstanceUid([0x83; 16]);
    let mut stored = fleet_server::domain::agent_store::tests::record();
    stored.assignment = Some(Assignment {
        deployment: "stable".to_string(),
        package: None,
        configurations: BTreeMap::from([("base".to_string(), hash.clone())]),
    });
    let agents = fleet_server::stores::postgres::PgAgentStore::new(database.clone());
    agents.put(&uid, &stored).expect("put");
    agents
        .release(
            &[fleet_server::domain::configs::Pinned {
                configuration: "base".to_string(),
                hash: hash.clone(),
                revision: pinned,
            }],
            &[(uid, stored)],
        )
        .expect("release");
    configs.save("base", &saved).expect("save again");

    let state = on_postgres(
        &database,
        Box::new(
            fleet_server::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
        ),
    );
    let retained = |state: &AppState| {
        state
            .configurations()
            .get("base")
            .expect("base")
            .retained
            .contains_key(&hash)
    };
    assert!(retained(&state), "pinned while the Agent is stored");
    assert!(state.snapshot().is_empty(), "held nowhere");
    assert!(state.forget_agent(&uid).is_ok(), "silent, so forgotten");
    assert!(!retained(&state), "collected with it");
}

/// A re-key whose move of the stored record fails leaves the Agent under the identity it has:
/// the reply assigns no new one, the record stays stored and held under the old uid, and the
/// session is not ended as one of an Agent forgotten.
/// Verifies: SRV-fleet-record-agents-hosts
#[test]
fn a_rekey_whose_move_fails_keeps_the_agent_under_its_identity() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_rekeys.clone();
    let a = on_postgres(&database, Box::new(hooked));
    let uid = InstanceUid([0x67; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));

    failing.store(true, Ordering::SeqCst);
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = a.process(rekey, Transport::WebSocket, Some(7));
    assert_eq!(answered.uid, Some(uid), "carried under its identity");
    assert!(
        answered.reply.agent_identification.is_none(),
        "no new identity is assigned"
    );
    assert!(a.take_forgotten(7).is_empty(), "its session goes on");
    assert_eq!(view(&a, &uid).instance_uid, uid.to_string());
    assert_eq!(
        test.rows("SELECT instance_uid FROM agents"),
        [vec![Some(uid.to_string())]],
        "the record stays stored under it"
    );
}

/// A report that re-keyed its Agent and then finds it no longer carried, its connection
/// marked closed meanwhile, goes on under the identity it assigned rather than start again
/// from the message: a next round would mint a second identity and leave the first record
/// behind. The Agent stays disconnected, as the closed connection left it.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
#[test]
fn a_report_that_rekeyed_its_agent_does_not_start_again() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let of: Arc<OnceLock<std::sync::Weak<AppState>>> = Arc::new(OnceLock::new());
    let uid = InstanceUid([0x9c; 16]);
    let armed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let probe: Probe = {
        let (of, armed) = (of.clone(), armed.clone());
        Arc::new(move |call, _| {
            if call == "rebind" && armed.swap(false, Ordering::SeqCst) {
                // The connection closes while the report moves the binding.
                let a = of.get().and_then(std::sync::Weak::upgrade).expect("A");
                a.mark_disconnected(&[uid], 7);
            }
        })
    };
    let revocations = Revocations::open(
        Box::new(ProbedLedger {
            inner: Box::new(fleet_server::stores::postgres::PgLedgerStore::new(
                database.clone(),
            )),
            probe,
        }),
        Arc::new(fleet_server::clock::SystemClock),
        Vec::new(),
    )
    .expect("revocations");
    let a = Arc::new(
        AppState::with_stores(
            Box::new(fleet_server::stores::postgres::PgAgentStore::new(
                database.clone(),
            )),
            Box::new(fleet_server::stores::postgres::PgConfigBackend::new(
                database.clone(),
            )),
            Box::new(fleet_server::clock::SystemClock),
        )
        .expect("state")
        .with_revocations(Some(Arc::new(revocations))),
    );
    of.set(Arc::downgrade(&a)).expect("set once");
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let host = of_host("h9c");
    a.process_presented(report(&uid, 1), Transport::WebSocket, Some(7), Some(&host));
    armed.store(true, Ordering::SeqCst);
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = a.process_presented(rekey, Transport::WebSocket, Some(7), Some(&host));
    let assigned = answered
        .reply
        .agent_identification
        .as_ref()
        .map(|identification| identification.new_instance_uid.clone())
        .expect("re-keyed");
    let rows = test.rows("SELECT instance_uid FROM agents");
    assert_eq!(rows.len(), 1, "one record: {rows:?}");
    assert_eq!(
        answered.uid.map(|uid| uid.as_bytes().to_vec()),
        Some(assigned)
    );
    let moved = answered.uid.expect("the new identity");
    assert!(
        !view(&a, &moved).connected,
        "left disconnected, as its closed connection left it"
    );
}

/// A probe that notes each call with whether the fleet lock of the state `of` names was free
/// as it was made.
fn lock_probe(
    of: &Arc<OnceLock<std::sync::Weak<AppState>>>,
    seen: &Arc<Mutex<Vec<(&'static str, bool)>>>,
) -> Probe {
    let (of, seen) = (of.clone(), seen.clone());
    Arc::new(move |call, _| {
        let free = of
            .get()
            .and_then(std::sync::Weak::upgrade)
            .is_none_or(|state| fleet_lock_is_free(&state));
        seen.lock().expect("seen lock").push((call, free));
    })
}

/// No call a report makes to the database holds the fleet lock: the creation of a new Agent's
/// record, the binding of its `instance_uid` and the write of its Host, its take, the read of
/// its group's Client Agents another instance carries, the write of what it reported, and a
/// re-key it asks for with the move of its binding are each made with the lock free, so no
/// other report waits for them.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
#[test]
fn a_report_holds_the_fleet_lock_across_no_call_to_the_database() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    // Another instance carries an Agent of the same Host, so placing this one reads it.
    let b = on_postgres(
        &database,
        Box::new(fleet_server::stores::postgres::PgAgentStore::new(
            database.clone(),
        )),
    );
    let elsewhere = InstanceUid([0x90; 16]);
    b.process_presented(
        report(&elsewhere, 1),
        Transport::WebSocket,
        Some(1),
        Some(&of_host("h91")),
    );
    let (of, seen) = (Arc::new(OnceLock::new()), Arc::new(Mutex::new(Vec::new())));
    let probe = lock_probe(&of, &seen);
    *hooked.probe.lock().expect("hook lock") = Some(probe.clone());
    let revocations = Revocations::open(
        Box::new(ProbedLedger {
            inner: Box::new(fleet_server::stores::postgres::PgLedgerStore::new(
                database.clone(),
            )),
            probe,
        }),
        Arc::new(fleet_server::clock::SystemClock),
        Vec::new(),
    )
    .expect("revocations");
    let a = Arc::new(
        AppState::with_stores(
            Box::new(hooked),
            Box::new(fleet_server::stores::postgres::PgConfigBackend::new(
                database.clone(),
            )),
            Box::new(fleet_server::clock::SystemClock),
        )
        .expect("state")
        .with_revocations(Some(Arc::new(revocations))),
    );
    of.set(Arc::downgrade(&a)).expect("set once");
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);

    let uid = InstanceUid([0x91; 16]);
    let host = of_host("h91");
    a.process_presented(report(&uid, 1), Transport::WebSocket, Some(7), Some(&host));
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = a.process_presented(rekey, Transport::WebSocket, Some(7), Some(&host));
    assert!(
        answered.reply.agent_identification.is_some(),
        "re-keyed: {:?}",
        answered.reply
    );

    let seen = seen.lock().expect("seen lock").clone();
    for call in [
        "create_within",
        "get_many",
        "bind_seen",
        "write_host_act",
        "take",
        "write_report",
        "rekey",
        "rebind",
    ] {
        assert!(
            seen.iter().any(|(made, _)| *made == call),
            "{call} was made: {seen:?}"
        );
    }
    let held: Vec<&(&str, bool)> = seen.iter().filter(|(_, free)| !free).collect();
    assert!(held.is_empty(), "the fleet lock was held across {held:?}");
}

/// A new Agent forgotten through another instance between its creation here and the end of
/// the report that created it is created anew by a next round of that report, so what is held
/// is stored.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
#[test]
fn a_new_agent_forgotten_while_its_report_runs_is_created_anew() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_take = hooked.after_take.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let uid = InstanceUid([0x9a; 16]);
    {
        let on = Arc::downgrade(&a);
        let gone = format!("DELETE FROM agents WHERE instance_uid = '{uid}'");
        let test = test.sql_runner();
        *after_take.lock().expect("hook lock") = Some(Box::new(move || {
            test(&gone);
            on.upgrade()
                .expect("A")
                .take_up_agents(&HashSet::from([uid]))
                .expect("A hears the Agent forgotten");
        }));
    }
    let answered = a.process(report(&uid, 1), Transport::WebSocket, Some(8));
    assert_eq!(answered.uid, Some(uid), "carried");
    assert!(view(&a, &uid).connected, "held");
    assert_eq!(
        test.rows(&format!(
            "SELECT instance_uid FROM agents WHERE instance_uid = '{uid}'"
        ))
        .len(),
        1,
        "stored anew"
    );
}

/// A restart requested through one instance after the carrying instance cleared the one it
/// delivers, but before it took the clear into memory, is not lost: the take-up of its
/// announcement waits for the delivery, which holds the Agent's own lock, and then holds the
/// request, which is sent next.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn a_restart_requested_between_a_deliverys_clear_and_its_end_is_sent_next() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_clear = hooked.after_clear.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    let b = Arc::new(on_postgres(
        &database,
        Box::new(fleet_server::stores::postgres::PgAgentStore::new(
            database.clone(),
        )),
    ));
    let uid = InstanceUid([0x99; 16]);
    a.process(restartable(&uid, 1), Transport::WebSocket, Some(1));
    assert!(a.request_restart(&uid).is_ok(), "queued");

    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let waits_before = a.agent_lock_waits();
    let (answered, answering) = std::sync::mpsc::channel();
    {
        let (on, b, finished) = (Arc::downgrade(&a), b.clone(), finished.clone());
        *after_clear.lock().expect("hook lock") = Some(Box::new(move || {
            let a = on.upgrade().expect("A");
            let (again, done) = (a.clone(), finished.clone());
            std::thread::spawn(move || {
                let requested = b.request_restart(&uid).is_ok();
                // The announcement, once the request committed.
                let named = HashSet::from([uid]);
                let taken =
                    again.take_up_agents(&named).is_ok() && again.take_up_restarts(&named).is_ok();
                done.store(true, Ordering::SeqCst);
                let _ = answered.send(requested && taken);
            });
            until("the take-up waits for the delivery or is done", || {
                a.agent_lock_waits() > waits_before || finished.load(Ordering::SeqCst)
            });
        }));
    }
    assert!(
        a.restart_command_for(&uid, 1).is_some(),
        "the first restart is delivered"
    );
    assert!(
        answering
            .recv_timeout(Duration::from_secs(30))
            .expect("the request and its take-up are answered"),
        "requested and taken up"
    );
    assert!(
        a.restart_command_for(&uid, 1).is_some(),
        "the request made between the clear and the delivery's end is sent next"
    );
}

/// The same request taken up after a missed notification, which names no Agent, is not lost
/// either: the catch-up reads the restart the store queues under the Agent's own lock, waits
/// for the delivery, and holds the request, which is sent next.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn a_restart_requested_between_a_deliverys_clear_and_its_end_is_sent_after_a_missed_notification() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_clear = hooked.after_clear.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    let b = Arc::new(on_postgres(
        &database,
        Box::new(fleet_server::stores::postgres::PgAgentStore::new(
            database.clone(),
        )),
    ));
    let uid = InstanceUid([0x96; 16]);
    a.process(restartable(&uid, 1), Transport::WebSocket, Some(1));
    assert!(a.request_restart(&uid).is_ok(), "queued");

    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let waits_before = a.agent_lock_waits();
    let (answered, answering) = std::sync::mpsc::channel();
    {
        let (on, b, finished) = (Arc::downgrade(&a), b.clone(), finished.clone());
        *after_clear.lock().expect("hook lock") = Some(Box::new(move || {
            let a = on.upgrade().expect("A");
            let (again, done) = (a.clone(), finished.clone());
            std::thread::spawn(move || {
                let requested = b.request_restart(&uid).is_ok();
                // The announcement is missed: the instance catches up, as it does then.
                let taken = again.catch_up().is_ok();
                done.store(true, Ordering::SeqCst);
                let _ = answered.send(requested && taken);
            });
            until("the take-up waits for the delivery or is done", || {
                a.agent_lock_waits() > waits_before || finished.load(Ordering::SeqCst)
            });
        }));
    }
    assert!(
        a.restart_command_for(&uid, 1).is_some(),
        "the first restart is delivered"
    );
    assert!(
        answering
            .recv_timeout(Duration::from_secs(30))
            .expect("the request and its take-up are answered"),
        "requested and taken up"
    );
    assert!(
        a.restart_command_for(&uid, 1).is_some(),
        "the request made between the clear and the delivery's end is sent next"
    );
}

/// A restart requested through one instance while the instance that carries the Agent
/// delivers the one queued before is not lost, however the two meet: where the request came
/// before the delivery's clear, the restart sent is both; where it came after, it stays queued
/// and is sent next, once the carrying instance takes the announcement up.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn a_restart_requested_through_one_instance_while_another_delivers_one_stays_until_sent() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let on = || {
        Arc::new(on_postgres(
            &database,
            Box::new(fleet_server::stores::postgres::PgAgentStore::new(
                database.clone(),
            )),
        ))
    };
    let (a, b) = (on(), on());
    let uid = InstanceUid([0x97; 16]);
    a.process(restartable(&uid, 1), Transport::WebSocket, Some(1));
    let queued = || {
        test.rows(&format!(
            "SELECT restart_pending::text FROM agents WHERE instance_uid = '{uid}'"
        ))[0][0]
            .clone()
            .expect("a value")
            == "true"
    };
    let (mut merged, mut after) = (0, 0);
    for round in 0..40u64 {
        assert!(a.request_restart(&uid).is_ok(), "round {round}: queued");
        let met = Arc::new(std::sync::Barrier::new(2));
        let delivering = {
            let (a, met) = (a.clone(), met.clone());
            std::thread::spawn(move || {
                met.wait();
                // Later by a step each round, so the request meets the delivery before its
                // clear, during it, and after it.
                std::thread::sleep(Duration::from_micros(round * 25));
                a.restart_command_for(&uid, 1).is_some()
            })
        };
        let requesting = {
            let (a, b, met) = (a.clone(), b.clone(), met.clone());
            std::thread::spawn(move || {
                met.wait();
                let requested = b.request_restart(&uid).is_ok();
                // The announcement reaches the carrying instance once the request committed,
                // which takes the Agent up and then its kept restarts, as a notice does.
                let named = HashSet::from([uid]);
                a.take_up_agents(&named).expect("taken up");
                a.take_up_restarts(&named).expect("taken up");
                requested
            })
        };
        assert!(
            delivering.join().expect("delivery"),
            "round {round}: the first restart is delivered"
        );
        assert!(
            requesting.join().expect("request"),
            "round {round}: the second request is answered"
        );
        if queued() {
            after += 1;
            assert!(
                a.restart_command_for(&uid, 1).is_some(),
                "round {round}: the request that stayed queued is sent next"
            );
            assert!(!queued(), "round {round}: sending it cleared it");
        } else {
            merged += 1;
            assert!(
                a.restart_command_for(&uid, 1).is_none(),
                "round {round}: a request the delivery took is not sent twice"
            );
        }
    }
    eprintln!("{merged} requests taken by the delivery, {after} queued after it");
}

/// A label set while a report reads the Agent's record from the store, before it holds it, is
/// not undone by what the read found: the label waits for the report, which holds the Agent's
/// own lock, and is then taken into the record held.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_label_set_while_a_report_reads_the_record_is_not_undone() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_get = hooked.after_get.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    let b = on_postgres(
        &database,
        Box::new(fleet_server::stores::postgres::PgAgentStore::new(
            database.clone(),
        )),
    );
    let uid = InstanceUid([0x96; 16]);
    b.process(report(&uid, 1), Transport::Http, None);
    label(&b, &uid, &[("tier", "edge")]);

    let (labelled, labelling) = std::sync::mpsc::channel();
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let waits_before = a.agent_lock_waits();
    {
        let (on, finished) = (Arc::downgrade(&a), finished.clone());
        *after_get.lock().expect("hook lock") = Some(Box::new(move || {
            let a = on.upgrade().expect("A");
            let (again, done) = (a.clone(), finished.clone());
            std::thread::spawn(move || {
                label(&again, &uid, &[("tier", "core")]);
                done.store(true, Ordering::SeqCst);
                let _ = labelled.send(());
            });
            until("the label waits for the report or is done", || {
                a.agent_lock_waits() > waits_before || finished.load(Ordering::SeqCst)
            });
        }));
    }
    a.process(report(&uid, 2), Transport::Http, None);
    labelling
        .recv_timeout(Duration::from_secs(30))
        .expect("the label is set");
    assert_eq!(view(&a, &uid).labels["tier"], "core", "the label set stays");
}

/// A report whose Agent leaves memory while it reads and writes the store — forgotten through
/// another instance — starts again from what the store holds then, and the Agent is held
/// under a record created anew.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
#[test]
fn a_report_whose_agent_leaves_memory_meanwhile_starts_again() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_take = hooked.after_take.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let uid = InstanceUid([0x97; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    {
        let on = Arc::downgrade(&a);
        let gone = format!("DELETE FROM agents WHERE instance_uid = '{uid}'");
        let test = test.sql_runner();
        *after_take.lock().expect("hook lock") = Some(Box::new(move || {
            test(&gone);
            on.upgrade()
                .expect("A")
                .take_up_agents(&HashSet::from([uid]))
                .expect("A hears the Agent forgotten");
        }));
    }
    let answered = a.process(report(&uid, 2), Transport::WebSocket, Some(8));
    assert_eq!(answered.uid, Some(uid), "carried");
    assert!(view(&a, &uid).connected, "held");
    assert_eq!(
        test.rows(&format!(
            "SELECT instance_uid FROM agents WHERE instance_uid = '{uid}'"
        ))
        .len(),
        1,
        "stored anew"
    );
}

/// A report whose Agent leaves memory in each of its rounds is answered `Unavailable`, so the
/// Agent retries, rather than starting again without end.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_report_whose_agent_leaves_memory_in_every_round_is_answered_unavailable() {
    let Some(test) = fleet_server::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(fleet_server::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let probe = hooked.probe.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let uid = InstanceUid([0x98; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    let rounds = Arc::new(AtomicU64::new(0));
    {
        let (on, rounds) = (Arc::downgrade(&a), rounds.clone());
        let other = fleet_server::stores::postgres::PgAgentStore::new(database.clone());
        let gone = format!("DELETE FROM agents WHERE instance_uid = '{uid}'");
        let test = test.sql_runner();
        *probe.lock().expect("hook lock") = Some(Arc::new(move |call, _| {
            if call != "take" {
                return;
            }
            rounds.fetch_add(1, Ordering::SeqCst);
            // Forgotten and heard of here, then stored again by another instance.
            test(&gone);
            on.upgrade()
                .expect("A")
                .take_up_agents(&HashSet::from([uid]))
                .expect("A hears the Agent forgotten");
            other
                .put(&uid, &fleet_server::domain::agent_store::tests::record())
                .expect("stored again");
        }));
    }
    let answered = a.process(report(&uid, 2), Transport::WebSocket, Some(8));
    assert_eq!(rounds.load(Ordering::SeqCst), REPORT_ROUNDS as u64);
    assert!(
        answered
            .reply
            .error_response
            .as_ref()
            .is_some_and(|error| error.error_message.contains("retry later")),
        "answered unavailable: {:?}",
        answered.reply
    );
    assert_eq!(answered.uid, None);
}
