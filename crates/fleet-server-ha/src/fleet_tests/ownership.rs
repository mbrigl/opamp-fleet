//! Who carries an Agent where several instances share a database: takes, leases, the presence
//! written, put-backs of restarts and calls whose answer is lost.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fleet_server::domain::agent_store::{AgentStore, Transport};
use fleet_server::domain::labels::LabelError;
use fleet_server::fleet::fixtures::*;
use fleet_server::fleet::{AppState, RestartError};
use fleet_server::trust::revocation::Revocations;
use hivevm_opamp::proto::{
    AgentDescription, AgentToServer, AgentToServerFlags, ServerErrorResponseType,
};
use hivevm_opamp::uid::InstanceUid;

use super::{delivering_on, on_postgres};

/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_restart_whose_send_failed_is_queued_again_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let state = on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::open(database.clone()).expect("open")),
    );
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone());
    a_restart_whose_send_failed_is_queued_again(&state, &stored);
}

/// Verifies: SRV-state-stores-contract-pair, SRV-fleet-record-agents-hosts
#[test]
fn a_restart_request_the_store_refuses_queues_nothing_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_restarts.clone();
    let state = on_postgres(&database, Box::new(hooked));
    state.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone());
    a_restart_request_the_store_refuses_queues_nothing(&state, &failing, &stored);
}

/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
/// Verifies: SRV-status-ends-put-back-restart
#[test]
fn a_status_of_a_put_back_restart_clears_it_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_restarts.clone();
    let state = on_postgres(&database, Box::new(hooked));
    state.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone());
    a_status_of_a_put_back_restart_clears_it(&state, &failing, &stored);
}

/// On PostgreSQL the announcement of a request through another instance is what drops a
/// put-back kept here: once it is taken up, the request's delivery there leaves nothing for a
/// retry here to restart again.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_request_announced_by_another_instance_drops_a_kept_put_back_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.shared();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_restarts.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let following = {
        let _entered = runtime.enter();
        crate::instance::follow(&database, a.clone(), None)
    };
    until("the first read once listening", || following.reads() > 0);
    let uid = InstanceUid([0x3a; 16]);
    kept_put_back(&a, &failing, &uid);
    let kept = || kept_restarts(&a).len();
    assert_eq!(kept(), 1, "kept for retry");

    let other = crate::stores::postgres::PgAgentStore::new(test.shared());
    assert_eq!(
        other.set_restart_pending(&uid, true),
        Ok(Some(false)),
        "requested through another instance"
    );
    until("the request taken up", || kept() == 0);
    assert_eq!(
        other.set_restart_pending(&uid, false),
        Ok(Some(true)),
        "delivered there"
    );
    assert_eq!(a.retry_restarts(), 0, "nothing is kept");
    assert_eq!(
        other.get(&uid).map(|r| r.map(|r| r.restart_pending)),
        Ok(Some(false)),
        "no second restart"
    );
}

/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_restarts.clone();
    let state = on_postgres(&database, Box::new(hooked));
    state.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone());
    a_rekey_on_the_same_instance_leaves_nothing_under_the_old_identity(&state, &failing, &stored);
}

/// Verifies: SRV-peer-is-host-or-certificate, Q-2
#[test]
fn a_forgotten_agent_leaves_nothing_behind_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let hooks = (
        hooked.failing_restarts.clone(),
        hooked.failing_rekeys.clone(),
        hooked.failing_moved.clone(),
    );
    let state = on_postgres(&database, Box::new(hooked));
    state.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    a_forgotten_agent_leaves_nothing_behind(&state, [&hooks.0, &hooks.1, &hooks.2], true);
}

/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_kept_put_back_follows_a_rekey_the_agent_asks_for_on_postgres() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_restarts.clone();
    let state = on_postgres(&database, Box::new(hooked));
    state.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone());
    a_kept_put_back_follows_a_rekey_the_agent_asks_for(&state, &failing, &stored);
}

/// A kept put-back follows a re-key whose answer was lost and whose read back failed, once a
/// read again of what is held reads it back as moved: the retry queues the restart on the new
/// identity.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_kept_put_back_follows_a_rekey_read_back_as_moved() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    a_kept_put_back_follows_a_rekey_read_back(&test, false);
}

/// A try of a kept put-back that finds the row gone while a re-key of this instance's own is
/// not read back yet keeps it, and the read back moves it: the restart is queued on the new
/// identity, not dropped.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_kept_put_back_tried_before_its_rekey_is_read_back_follows_it() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    a_kept_put_back_follows_a_rekey_read_back(&test, true);
}

/// A kept put-back and a re-key of its Agent whose answer was lost and whose read back failed;
/// the store answers again, a try is made before the read back where `tried_first`, and the
/// put-back is tried until it holds.
fn a_kept_put_back_follows_a_rekey_read_back(
    test: &crate::stores::postgres::testing::TestDatabase,
    tried_first: bool,
) {
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let (failing, losing, unreadable) = (
        hooked.failing_restarts.clone(),
        hooked.losing_rekeys.clone(),
        hooked.failing_moved.clone(),
    );
    let a = on_postgres(&database, Box::new(hooked));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone());
    let uid = InstanceUid([0x3c; 16]);
    kept_put_back(&a, &failing, &uid);
    losing.store(true, Ordering::SeqCst);
    unreadable.store(true, Ordering::SeqCst);
    let mut rekey = restartable(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = a.process(rekey, Transport::WebSocket, Some(1));
    losing.store(false, Ordering::SeqCst);
    assert_eq!(answered.uid, Some(uid), "not known: it keeps its identity");
    unreadable.store(false, Ordering::SeqCst);
    if tried_first {
        assert_eq!(
            a.retry_restarts(),
            1,
            "kept while the re-key is not read back"
        );
    }
    a.catch_up().expect("read again");
    let held = held_by(&a);
    assert_eq!(held.len(), 1);
    let new = InstanceUid::parse(&held[0]).expect("a uid");
    assert_ne!(new, uid, "read back as moved");
    let kept = (0..8).map(|_| a.retry_restarts()).find(|kept| *kept == 0);
    assert_eq!(kept, Some(0), "the retry held");
    assert_eq!(
        queued(&stored, &new),
        Some(true),
        "queued on the new identity"
    );
}

/// An instance on PostgreSQL loads no Agent record when it starts, holds none until one
/// reports to it, and reads again only the ones it holds when it reads everything again.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-state-stores-contract-pair
#[test]
fn an_instance_on_postgres_loads_no_fleet_and_reads_again_only_what_it_holds() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let elsewhere = InstanceUid([0x81; 16]);
    crate::stores::postgres::PgAgentStore::new(database.clone())
        .put(
            &elsewhere,
            &fleet_server::domain::agent_store::tests::record(),
        )
        .expect("another instance's record");
    let hooked = Hooked::new(Box::new(
        crate::stores::postgres::PgAgentStore::open(database.clone()).expect("open"),
    ));
    let loads = hooked.loads.clone();
    let state = on_postgres(&database, Box::new(hooked));
    assert!(state.snapshot().is_empty(), "it holds no Agent");
    let here = InstanceUid([0x82; 16]);
    state.process(report(&here, 1), Transport::WebSocket, Some(1));
    let held: Vec<String> = state
        .snapshot()
        .into_iter()
        .map(|v| v.instance_uid)
        .collect();
    assert_eq!(
        held,
        [here.to_string()],
        "it holds the Agent that reported to it"
    );
    state.catch_up().expect("read everything again");
    assert_eq!(
        loads.load(Ordering::SeqCst),
        0,
        "no record loaded but those it holds"
    );
    assert_eq!(
        state.fleet_view().expect("fleet").len(),
        2,
        "both are in the fleet"
    );
}

/// What an instance wrote of an Agent's presence, the count of takes among it, leaves with the
/// Agent wherever it leaves what the instance holds: when it is forgotten here, when it was
/// forgotten through another instance, and under its old identity when it is re-keyed.
/// Verifies: SRV-fleet-record-agents-hosts
#[test]
fn what_was_written_of_an_agents_presence_leaves_with_it() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let on = |lease: &str| {
        let state = on_postgres(
            &database,
            Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
        );
        state.serve_under(tokio::sync::watch::channel(Some(lease.to_string())).1);
        state
    };
    let (a, b) = (
        on("00000000-0000-7000-8000-00000000000a"),
        on("00000000-0000-7000-8000-00000000000b"),
    );
    let (forgotten, elsewhere, rekeyed) = (
        InstanceUid([0x71; 16]),
        InstanceUid([0x72; 16]),
        InstanceUid([0x73; 16]),
    );
    for (conn, uid) in (1..).zip([forgotten, elsewhere, rekeyed]) {
        a.process(report(&uid, 1), Transport::WebSocket, Some(conn));
        assert_eq!(presence_kept(&a, &uid), (true, true), "taken");
    }

    a.mark_disconnected(&[forgotten], 1);
    a.mark_disconnected(&[elsewhere], 2);
    assert!(a.forget_agent(&forgotten).is_ok(), "forget here");
    assert_eq!(
        presence_kept(&a, &forgotten),
        (false, false),
        "forgotten here"
    );

    assert!(b.forget_agent(&elsewhere).is_ok(), "forget through B");
    // A report that changes the record finds it gone.
    let mut changed = report(&elsewhere, 3);
    changed.health = Some(hivevm_opamp::proto::ComponentHealth {
        healthy: true,
        ..Default::default()
    });
    a.process(changed, Transport::WebSocket, Some(2));
    assert_eq!(
        presence_kept(&a, &elsewhere),
        (false, false),
        "forgotten through another instance"
    );

    let mut rekey = report(&rekeyed, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    a.process(rekey, Transport::WebSocket, Some(3));
    assert_eq!(presence_kept(&a, &rekeyed), (false, false), "re-keyed");
}

/// An instance that heard another took an Agent reads its holder under the Agent's own lock: a
/// take of its own by the Agent's new connection here, made while the holder is read, waits
/// for the read and keeps the Agent carried.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn an_agent_taken_back_here_while_its_holder_is_read_stays_carried() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_holders = hooked.after_holders.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(
        tokio::sync::watch::channel(Some("00000000-0000-7000-8000-00000000000a".to_string())).1,
    );
    let b = on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    );
    b.serve_under(
        tokio::sync::watch::channel(Some("00000000-0000-7000-8000-00000000000b".to_string())).1,
    );
    let uid = InstanceUid([0x74; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    b.process(report(&uid, 2), Transport::WebSocket, Some(9));
    // While A reads the holder, the Agent's old connection to A closes and it connects to A
    // again, which takes it back.
    let again = a.clone();
    let (taken_back, taking_back) = std::sync::mpsc::channel();
    *after_holders.lock().expect("hook lock") = Some(Box::new(move || {
        std::thread::spawn(move || {
            again.mark_disconnected(&[uid], 7);
            again.process(report(&uid, 3), Transport::WebSocket, Some(8));
            let _ = taken_back.send(());
        });
    }));
    a.catch_up().expect("release");
    assert!(
        after_holders.lock().expect("hook lock").is_none(),
        "the take came while the holder was read"
    );
    taking_back
        .recv_timeout(Duration::from_secs(30))
        .expect("the Agent's new connection is answered");
    assert!(view(&a, &uid).connected, "still carried");
}

/// On PostgreSQL a first report here whose read of the stored record failed goes on from the
/// record another instance created, as it is stored: its labels are held, and a report the
/// binding then refuses leaves it stored and its Agent carried where it is.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_record_another_instance_created_is_taken_as_stored_and_never_removed() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_gets.clone();
    let a = on_postgres(&database, Box::new(hooked));
    let b = on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    );
    let (bound, labelled) = (InstanceUid([0x61; 16]), InstanceUid([0x62; 16]));
    for uid in [bound, labelled] {
        b.process_presented(report(&uid, 1), Transport::Http, None, Some(&of_host("h1")));
    }
    label(&b, &labelled, &[("tier", "edge")]);

    failing.store(1, Ordering::SeqCst);
    let refused = a.process_presented(
        report(&bound, 2),
        Transport::Http,
        None,
        Some(&of_host("h2")),
    );
    assert!(
        refused.reply.error_response.is_some(),
        "the binding refuses it"
    );
    assert_eq!(
        test.rows(&format!(
            "SELECT instance_uid FROM agents WHERE instance_uid = '{bound}'"
        ))
        .len(),
        1,
        "the record B created stays"
    );

    failing.store(1, Ordering::SeqCst);
    a.process_presented(
        report(&labelled, 2),
        Transport::Http,
        None,
        Some(&of_host("h1")),
    );
    assert_eq!(view(&a, &labelled).labels["tier"], "edge", "held as stored");
}

/// A label change made on A after A's take-up read the records, before it took the fleet lock,
/// is not undone by what that read found: what differs is read again under the lock. A never
/// hears its own announcement, so nothing else would correct it.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_take_up_never_undoes_a_newer_act_of_its_own_instance() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_get_many = hooked.after_get_many.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    let b = on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    );
    let uid = InstanceUid([0x63; 16]);
    a.process(report(&uid, 1), Transport::Http, None);
    label(&b, &uid, &[("tier", "edge")]);

    // A's take-up reads B's labels in its first read; then an operator sets other labels
    // through A.
    let on_a = Arc::downgrade(&a);
    *after_get_many.lock().expect("hook lock") = Some(Box::new(move || {
        let a = on_a.upgrade().expect("A");
        // Another thread tries the fleet lock, so a first read under it fails here rather
        // than deadlocking on the label.
        let held = a.clone();
        let locked = std::thread::spawn(move || !fleet_lock_is_free(&held))
            .join()
            .expect("tried");
        assert!(!locked, "the first read comes before the fleet lock");
        label(&a, &uid, &[("tier", "core")]);
    }));
    a.take_up_agents(&HashSet::from([uid])).expect("take up");
    assert!(
        after_get_many.lock().expect("hook lock").is_none(),
        "the act came after the first read"
    );
    assert_eq!(view(&a, &uid).labels["tier"], "core", "A's own act stays");
}

/// A take-up reads the records of the Agents it holds in one read before the fleet lock, and
/// what differs again under the lock in one read, however many records differ: neither read
/// takes one round trip per record.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_take_up_reads_again_what_differs_in_one_read() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let probe = hooked.probe.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    let b = on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    );
    let uids = [0x64, 0x65, 0x66].map(|byte| InstanceUid([byte; 16]));
    for uid in &uids {
        a.process(report(uid, 1), Transport::Http, None);
        label(&b, uid, &[("tier", "edge")]);
    }
    let reads = Arc::new(Mutex::new(Vec::new()));
    {
        let (reads, on) = (reads.clone(), Arc::downgrade(&a));
        *probe.lock().expect("hook lock") = Some(Arc::new(move |call, _| {
            if call != "get" && call != "get_many" {
                return;
            }
            // Whether the fleet lock is held at the read: another thread tries it.
            let a = on.upgrade().expect("A");
            let locked = std::thread::spawn(move || !fleet_lock_is_free(&a))
                .join()
                .expect("tried");
            reads.lock().expect("reads").push((call, locked));
        }));
    }

    a.take_up_agents(&HashSet::from(uids)).expect("take up");
    *probe.lock().expect("hook lock") = None;
    for uid in &uids {
        assert_eq!(view(&a, uid).labels["tier"], "edge", "{uid} taken up");
    }
    assert_eq!(
        reads.lock().expect("reads").clone(),
        [("get_many", false), ("get_many", true)],
        "one read of all three before the lock, and one under it"
    );
}

/// A catch-up after a missed notification takes up every kind of state this instance keeps of
/// the Agents it holds from one read of their records and one of their holders, however many
/// kinds there are: an assignment, labels, the labels of a Client Agent another instance
/// carries, which the group inherits, of a Host and behind a Gateway, a requested restart, a
/// put-back kept for retry, and a take. The Agents behind the Gateway are read once, before the
/// fleet lock.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_catch_up_reads_the_records_once_and_the_holders_once() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let (probe, failing) = (hooked.probe.clone(), hooked.failing_restarts.clone());
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(
        tokio::sync::watch::channel(Some("00000000-0000-7000-8000-00000000000a".to_string())).1,
    );
    let dir = tempfile::tempdir().expect("blobs");
    let b = delivering_on(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
        dir.path(),
    );
    b.serve_under(
        tokio::sync::watch::channel(Some("00000000-0000-7000-8000-00000000000b".to_string())).1,
    );
    let [client, agent, restarted, kept, taken, gateway, behind_client, behind] =
        [0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7, 0xa8].map(|byte| InstanceUid([byte; 16]));
    let subject = fleet_server::trust::revocation::SubjectValues::default;
    report_over(
        &b,
        "h1",
        subject(),
        client,
        &[("supervisor.kind.collector", "true")],
    );
    report_over(
        &b,
        "gw",
        subject(),
        gateway,
        &[("supervisor.kind.collector", "true"), ("host.id", "gw-1")],
    );
    assert!(b.set_gateway("gw", true).expect("marked"));
    report_over(
        &b,
        "gw",
        subject(),
        behind_client,
        &[("supervisor.kind.collector", "true"), ("host.id", "m-1")],
    );
    a.revocations()
        .expect("register")
        .reload_ledger()
        .expect("the binding and the mark B made");
    report_over(&a, "h1", subject(), agent, &[]);
    report_over(&a, "gw", subject(), behind, &[("host.id", "m-1")]);
    a.process(restartable(&restarted, 1), Transport::WebSocket, Some(1));
    kept_put_back(&a, &failing, &kept);
    a.process(report(&taken, 1), Transport::WebSocket, Some(2));

    // What B changes, A hears nothing of.
    label(&b, &client, &[("site", "wien")]);
    label(&b, &agent, &[("ring", "early")]);
    label(&b, &behind_client, &[("site", "graz")]);
    aim_at_the_early_ring(&b);
    assert!(b.rollout_to_agent(&agent, None).is_ok(), "released");
    assert!(b.request_restart(&restarted).is_ok(), "requested");
    assert!(b.request_restart(&kept).is_ok(), "requested again");
    b.process(report(&taken, 2), Transport::WebSocket, Some(9));

    let calls = Arc::new(Mutex::new(Vec::new()));
    {
        let (calls, on) = (calls.clone(), Arc::downgrade(&a));
        *probe.lock().expect("hook lock") = Some(Arc::new(move |call, _| {
            // Whether the fleet lock is held at the call: another thread tries it.
            let a = on.upgrade().expect("A");
            let locked = std::thread::spawn(move || !fleet_lock_is_free(&a))
                .join()
                .expect("tried");
            calls.lock().expect("calls").push((call, locked));
        }));
    }
    a.catch_up().expect("caught up");
    *probe.lock().expect("hook lock") = None;
    let calls = calls.lock().expect("calls").clone();
    let count = |name: &str| calls.iter().filter(|(call, _)| *call == name).count();
    assert_eq!(
        (
            count("get"),
            count("get_many"),
            count("holders"),
            count("query_page")
        ),
        (0, 1, 1, 1),
        "one read of the records, one of the holders and one of the Gateway: {calls:?}"
    );
    assert!(
        calls
            .iter()
            .all(|(call, locked)| *locked == (*call == "get_many")),
        "only the records are read under the fleet lock: {calls:?}"
    );

    let held = view(&a, &agent);
    assert_eq!(held.assigned_deployment, "early", "the assignment");
    assert_eq!(held.labels["ring"], "early", "the labels");
    assert_eq!(
        held.inherited_labels.get("site").map(String::as_str),
        Some("wien"),
        "the Client Agent's labels"
    );
    assert!(
        in_memory(&a, &restarted, |record| record.restart_pending).expect("held"),
        "the restart requested"
    );
    assert!(
        !kept_restarts(&a).contains(&kept),
        "the put-back, its restart queued again"
    );
    assert!(!view(&a, &taken).connected, "the take");
    assert_eq!(
        view(&a, &behind)
            .inherited_labels
            .get("site")
            .map(String::as_str),
        Some("graz"),
        "the labels of the Client Agent behind the Gateway"
    );
}

/// The hooks of A's store that the presence tests use.
struct PresenceHooks {
    losing_takes: Arc<std::sync::atomic::AtomicBool>,
    failing_takes: Arc<std::sync::atomic::AtomicBool>,
    after_presence: Arc<Mutex<Option<Act>>>,
    before_takes: Arc<Mutex<Option<Act>>>,
    after_takes: Arc<Mutex<Option<Act>>>,
    takes_reads: Arc<AtomicU64>,
}

/// Instance A on `database`, its store hooked, and B, serving under `LEASE_A` and `LEASE_B`;
/// neither lease is in the database, so neither is live.
fn hooked_pair(
    database: &Arc<crate::stores::postgres::Database>,
) -> (Arc<AppState>, Arc<AppState>, PresenceHooks) {
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let hooks = PresenceHooks {
        losing_takes: hooked.losing_takes.clone(),
        failing_takes: hooked.failing_takes.clone(),
        after_presence: hooked.after_presence.clone(),
        before_takes: hooked.before_takes.clone(),
        after_takes: hooked.after_takes.clone(),
        takes_reads: hooked.takes_reads.clone(),
    };
    let a = Arc::new(on_postgres(database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let b = Arc::new(on_postgres(
        database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    ));
    b.serve_under(tokio::sync::watch::channel(Some(LEASE_B.to_string())).1);
    (a, b, hooks)
}

/// The stored holder (`none` where it names none), `connected` and the count of takes of `uid`.
fn stored_presence(
    test: &crate::stores::postgres::testing::TestDatabase,
    uid: &InstanceUid,
) -> String {
    test.rows(&format!(
        "SELECT coalesce(holder::text, 'none') || ' ' || connected || ' ' || takes \
         FROM agents WHERE instance_uid = '{uid}'"
    ))
    .into_iter()
    .flatten()
    .flatten()
    .collect()
}

/// Waits for the system clock to reach its next millisecond, so a report after it moves the
/// presence an instance last wrote.
fn next_millisecond() {
    let now = || {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_millis()
    };
    let start = now();
    while now() == start {
        std::hint::spin_loop();
    }
}

/// An Agent whose connecting take was written and whose answer was lost, and that disconnects
/// before the next batch, has its row name no holder after that batch: the batch reads the
/// row's holder and count first and writes the disconnect under the count it read, once.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn the_goodbye_of_an_agent_whose_take_lost_its_answer_is_written() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, _b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x75; 16]);
    hooks.losing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    hooks.losing_takes.store(false, Ordering::SeqCst);
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 1"));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    assert_eq!(hooks.takes_reads.load(Ordering::SeqCst), 1, "read once");
    a.write_presence(LEASE_A).expect("A's next batch");
    assert_eq!(hooks.takes_reads.load(Ordering::SeqCst), 1, "and no more");
}

/// Of two Agents whose takes lost their answers, one B took since is not written by A's batch,
/// and one A took again after the batch first looked at it and before it read the rows is left
/// as that take wrote it.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_lost_take_whose_row_was_taken_since_writes_no_goodbye() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let (moved, back) = (InstanceUid([0x76; 16]), InstanceUid([0x77; 16]));
    hooks.losing_takes.store(true, Ordering::SeqCst);
    a.process(report(&moved, 1), Transport::WebSocket, Some(7));
    a.process(report(&back, 1), Transport::WebSocket, Some(8));
    hooks.losing_takes.store(false, Ordering::SeqCst);
    b.process(report(&moved, 2), Transport::WebSocket, Some(9));
    a.mark_disconnected(&[moved], 7);
    a.mark_disconnected(&[back], 8);
    let again = a.clone();
    *hooks.before_takes.lock().expect("hook lock") = Some(Box::new(move || {
        again.process(report(&back, 2), Transport::WebSocket, Some(10));
    }));
    a.write_presence(LEASE_A).expect("A's batch");
    assert!(
        hooks.before_takes.lock().expect("hook lock").is_none(),
        "the take came before the read"
    );
    assert_eq!(
        stored_presence(&test, &moved),
        format!("{LEASE_B} true 2"),
        "B's take stays"
    );
    assert_eq!(
        stored_presence(&test, &back),
        format!("{LEASE_A} true 2"),
        "A's new take stays"
    );
}

/// An Agent re-keyed on A that disconnects before A's next batch has the row under its new
/// identity name no holder after that batch: what A wrote of its presence moves with it.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn the_goodbye_of_an_agent_rekeyed_is_written_under_its_new_identity() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, _b, _hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x78; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = a.process(rekey, Transport::WebSocket, Some(7));
    let new = answered.uid.expect("carried");
    assert_ne!(new, uid, "re-keyed");
    assert_eq!(stored_presence(&test, &new), format!("{LEASE_A} true 1"));
    a.mark_disconnected(&[new], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &new), "none false 1");
}

/// How long the one call whose answer a test loses waits for it: short of the five seconds of
/// `lock_timeout` a read back that follows it waits for the row, and long enough for a
/// database slowed by the tests beside it.
const LOST_WITHIN: Duration = Duration::from_secs(3);

/// Runs `act` with every call on `database` bounded by [`LOST_WITHIN`], and the usual bound
/// again after it.
fn losing_the_answer_of<T>(
    database: &crate::stores::postgres::Database,
    act: impl FnOnce() -> T,
) -> T {
    database.bound_calls_by(LOST_WITHIN);
    let answered = act();
    database.bound_calls_by(crate::stores::postgres::testing::CALL_TIMEOUT);
    answered
}

/// Instance A on a database of the usual bound, with floors and a revocation list of a
/// `client` CA, following the notifications on a runtime of its own; it has read everything
/// once. The one call whose answer a test loses is bounded short ([`LOST_WITHIN`]).
struct LosingAnswers {
    a: Arc<AppState>,
    database: Arc<crate::stores::postgres::Database>,
    following: crate::instance::Following,
    _runtime: tokio::runtime::Runtime,
}

impl LosingAnswers {
    fn on(test: &crate::stores::postgres::testing::TestDatabase) -> Self {
        use fleet_server::RecordStores as _;
        let database = test.shared();
        let records = crate::shared::Records::Postgres(database.clone());
        let revocations = Revocations::open(
            records.ledger().expect("ledger"),
            Arc::new(fleet_server::clock::SystemClock),
            vec![fleet_server::trust::revocation::Authority {
                role: "client".to_string(),
                subject: "ab".repeat(32),
                name: "CN=test".to_string(),
            }],
        )
        .expect("revocations");
        let a = Arc::new(
            on_postgres(
                &database,
                Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
            )
            .with_revocations(Some(Arc::new(revocations)))
            .with_floors(Some(Arc::new(
                fleet_server::domain::floors::PackageFloors::open(records.floors())
                    .expect("floors"),
            ))),
        );
        a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
        let runtime = tokio::runtime::Runtime::new().expect("runtime");
        let following = {
            let _entered = runtime.enter();
            crate::instance::follow(&database, a.clone(), None)
        };
        until("the first read once listening", || following.reads() > 0);
        crate::stores::postgres::testing::spare_connections(&database);
        LosingAnswers {
            a,
            database,
            following,
            _runtime: runtime,
        }
    }

    /// Runs `act`, whose commit `gate` holds, and expects it to fail on its bound; then waits
    /// for the read it calls for, finds `taken_up` not yet, opens the gate and waits for it.
    fn lose_the_answer_of<T: std::fmt::Debug>(
        &self,
        gate: crate::stores::postgres::testing::Gate,
        act: impl FnOnce(&AppState) -> Result<T, String>,
        taken_up: impl Fn(&AppState) -> bool,
    ) {
        let reads = self.following.reads();
        let failed = losing_the_answer_of(&self.database, || act(&self.a))
            .expect_err("the call's answer is lost to its bound");
        assert!(failed.contains("no answer within"), "{failed}");
        until("the read the lost answer calls for", || {
            self.following.reads() > reads
        });
        assert!(!taken_up(&self.a), "the commit is held yet");
        gate.open();
        until("the commit taken up once it landed", || taken_up(&self.a));
    }
}

/// A label set whose commit lands after its call lost its answer is held in the memory of the
/// instance that carries the Agent once it lands, though its own notification is otherwise
/// passed over.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_label_whose_answer_was_lost_is_taken_up_once_it_commits() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let losing = LosingAnswers::on(&test);
    let uid = InstanceUid([0x28; 16]);
    losing
        .a
        .process(report(&uid, 1), Transport::WebSocket, Some(7));
    let gate = test.hold_commits("agents", 0x28_0001);
    losing.lose_the_answer_of(
        gate,
        |a| match a.set_labels(&uid, BTreeMap::from([("site".into(), "linz".into())])) {
            Ok(()) => Ok(()),
            Err(LabelError::Storage(e)) => Err(e),
            Err(_) => Err("refused".to_string()),
        },
        |a| {
            in_memory(a, &uid, |r| r.labels.clone())
                == Some(BTreeMap::from([("site".into(), "linz".into())]))
        },
    );
}

/// A floor set whose commit lands after its call lost its answer is served by the instance
/// that set it once it lands.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_floor_whose_answer_was_lost_is_taken_up_once_it_commits() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let losing = LosingAnswers::on(&test);
    let gate = test.hold_commits("package_floors", 0x28_0002);
    losing.lose_the_answer_of(
        gate,
        |a| {
            a.floors()
                .expect("floors")
                .put("otelcol", "1.2.0", vec![7; 64])
                .map_err(|e| format!("{e:?}"))
        },
        |a| {
            a.floors()
                .expect("floors")
                .all()
                .get("otelcol")
                .map(|floor| floor.version.clone())
                .as_deref()
                == Some("1.2.0")
        },
    );
}

/// A revocation whose commit lands after its call lost its answer is in the list of the
/// instance that made it once it lands, renewals aside.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_revocation_whose_answer_was_lost_is_taken_up_once_it_commits() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let losing = LosingAnswers::on(&test);
    let gate = test.hold_commits("revocations", 0x28_0003);
    losing.lose_the_answer_of(
        gate,
        |a| {
            a.revocations()
                .expect("revocations")
                .revoke_certificate("client", "0a1b")
                .map_err(|e| format!("{e:?}"))
        },
        |a| a.revocations().expect("revocations").list().len() == 1,
    );
}

/// A re-key whose commit lands after its call lost its answer is read back under a lock that
/// waits for it: the Agent is assigned the identity its record moved to, one row names it,
/// under that identity, and no record is created for the old one when it reports again.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_rekey_whose_answer_was_lost_is_read_back_and_stands() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let losing = LosingAnswers::on(&test);
    let (a, uid) = (losing.a.clone(), InstanceUid([0x29; 16]));
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    let gate = test.hold_commits("agents", 0x28_0004);
    let (answered, answer) = std::sync::mpsc::channel();
    let rekeying = std::thread::spawn({
        let (a, database) = (a.clone(), losing.database.clone());
        move || {
            let mut rekey = report(&uid, 2);
            rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
            let _ = answered.send(losing_the_answer_of(&database, || {
                a.process(rekey, Transport::WebSocket, Some(7))
            }));
        }
    });
    // Its commit is held; once the call lost its answer, its read back waits for the row.
    until("the read back waiting for the move, or the answer", || {
        rekeying.is_finished() || test.sessions("wait_event IN ('transactionid', 'tuple')") > 0
    });
    gate.open();
    let processed = answer
        .recv_timeout(Duration::from_secs(30))
        .expect("the re-key answers");
    rekeying.join().expect("the re-key's thread");
    let new = processed.uid.expect("carried");
    assert_ne!(new, uid, "re-keyed");
    assert_eq!(
        processed
            .reply
            .agent_identification
            .as_ref()
            .map(|id| id.new_instance_uid.clone()),
        Some(new.as_bytes().to_vec()),
        "the identity it moved to is assigned"
    );
    let stored = || -> Vec<String> {
        test.rows("SELECT instance_uid FROM agents")
            .into_iter()
            .flatten()
            .flatten()
            .collect()
    };
    assert_eq!(
        stored(),
        [new.to_string()],
        "one row, under the new identity"
    );
    a.process(report(&new, 3), Transport::WebSocket, Some(7));
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(
        stored(),
        [new.to_string()],
        "and still one after its next report"
    );
    let held: Vec<String> = a.snapshot().into_iter().map(|v| v.instance_uid).collect();
    assert_eq!(
        held,
        [new.to_string()],
        "A holds it under the new identity alone"
    );
}

/// A re-key whose answer was lost and whose read back failed is read back at the Agent's next
/// report, whether it asks again or not, and assigns the identity the record moved to; no other
/// is minted and no record is created for the old one.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_rekey_whose_read_back_failed_is_read_back_at_the_next_report() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let (losing, failing) = (hooked.losing_rekeys.clone(), hooked.failing_moved.clone());
    let a = on_postgres(&database, Box::new(hooked));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let uid = InstanceUid([0x2a; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    losing.store(true, Ordering::SeqCst);
    failing.store(true, Ordering::SeqCst);
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let first = a.process(rekey, Transport::WebSocket, Some(7));
    losing.store(false, Ordering::SeqCst);
    assert_eq!(first.uid, Some(uid), "not known: it keeps its identity");
    assert!(first.reply.agent_identification.is_none());
    let stored = || -> Vec<String> {
        test.rows("SELECT instance_uid FROM agents")
            .into_iter()
            .flatten()
            .flatten()
            .collect()
    };
    let moved_to = stored();
    assert_eq!(moved_to.len(), 1);
    assert_ne!(moved_to[0], uid.to_string(), "the move committed");
    let unknown = a.process(report(&uid, 3), Transport::WebSocket, Some(7));
    assert_eq!(unknown.uid, Some(uid), "not known still");
    // Held no more, as after a restart of what is held: a report under the old identity is
    // refused while the move is not known, and creates nothing.
    drop_from_memory(&a, &uid);
    let refused = a.process(report(&uid, 4), Transport::WebSocket, Some(7));
    assert_eq!(refused.uid, None, "not carried");
    assert_eq!(
        refused.reply.error_response.as_ref().map(|e| e.r#type),
        Some(ServerErrorResponseType::Unavailable as i32),
        "refused for now"
    );
    assert_eq!(stored(), moved_to, "no record for the old identity");
    failing.store(false, Ordering::SeqCst);
    let next = a.process(report(&uid, 5), Transport::WebSocket, Some(7));
    let new = next.uid.expect("carried");
    assert_eq!(new.to_string(), moved_to[0], "the identity it moved to");
    assert_eq!(
        next.reply
            .agent_identification
            .as_ref()
            .map(|id| id.new_instance_uid.clone()),
        Some(new.as_bytes().to_vec())
    );
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(
        stored(),
        moved_to,
        "one row, under the identity it moved to"
    );
    let held: Vec<String> = a.snapshot().into_iter().map(|v| v.instance_uid).collect();
    assert_eq!(held, moved_to, "A holds it under that identity alone");
}

/// A re-key whose answer was lost and whose read back failed, whose commit lands after that:
/// its own notification that the old identity is forgotten reads the re-key back, and what A
/// holds moves to the new identity, the Agent's session not ended. A disconnect on that session
/// under the old identity is written to the new row, and a report under the old identity, on a
/// new connection, is assigned the new one; one row names the Agent throughout.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_rekey_whose_read_back_failed_is_taken_up_when_its_commit_lands() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.shared();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let failing = hooked.failing_moved.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let following = {
        let _entered = runtime.enter();
        crate::instance::follow(&database, a.clone(), None)
    };
    until("the first read once listening", || following.reads() > 0);
    crate::stores::postgres::testing::spare_connections(&database);
    let uid = InstanceUid([0x2c; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.write_presence(LEASE_A).expect("A's batch");
    let gate = test.hold_commits("agents", 0x28_0007);
    failing.store(true, Ordering::SeqCst);
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = losing_the_answer_of(&database, || {
        a.process(rekey, Transport::WebSocket, Some(7))
    });
    assert_eq!(answered.uid, Some(uid), "not known: it keeps its identity");
    assert!(answered.reply.agent_identification.is_none());
    failing.store(false, Ordering::SeqCst);
    gate.open();
    let stored = || -> Vec<String> {
        test.rows("SELECT instance_uid FROM agents")
            .into_iter()
            .flatten()
            .flatten()
            .collect()
    };
    until("the move landed", || {
        stored().first().is_some_and(|row| *row != uid.to_string())
    });
    let new = InstanceUid::parse(&stored()[0]).expect("a uid");
    let held = || -> Vec<String> { a.snapshot().into_iter().map(|v| v.instance_uid).collect() };
    until("A holds it under the new identity", || {
        held() == [new.to_string()]
    });
    assert!(a.take_forgotten(7).is_empty(), "the session is not ended");
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert!(
        stored_presence(&test, &new).starts_with("none false"),
        "the disconnect is written to the new row: {}",
        stored_presence(&test, &new)
    );
    let next = a.process(report(&uid, 3), Transport::WebSocket, Some(8));
    assert_eq!(next.uid, Some(new), "assigned the identity it moved to");
    assert_eq!(
        next.reply
            .agent_identification
            .as_ref()
            .map(|id| id.new_instance_uid.clone()),
        Some(new.as_bytes().to_vec())
    );
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored(), [new.to_string()], "one row throughout");
    assert_eq!(held(), [new.to_string()]);
}

/// Instance A, its store hooked, following on a runtime of its own, and an Agent it carries on
/// connection 7 whose re-key lost its answer and whose read back failed; the move has
/// committed since, and its own notification's read back failed too, so A still holds the
/// Agent under its old identity. Answers A, the switch that fails the read backs, the old and
/// the new identity, and what keeps the instance running.
fn rekey_unknown_after_it_landed(
    test: &crate::stores::postgres::testing::TestDatabase,
) -> (
    Arc<AppState>,
    Arc<std::sync::atomic::AtomicBool>,
    InstanceUid,
    InstanceUid,
    tokio::runtime::Runtime,
) {
    let database = test.shared();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let (failing, reads) = (hooked.failing_moved.clone(), hooked.moved_reads.clone());
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let following = {
        let _entered = runtime.enter();
        crate::instance::follow(&database, a.clone(), None)
    };
    until("the first read once listening", || following.reads() > 0);
    crate::stores::postgres::testing::spare_connections(&database);
    let uid = InstanceUid([0x2d; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.write_presence(LEASE_A).expect("A's batch");
    let gate = test.hold_commits("agents", 0x28_0008);
    failing.store(true, Ordering::SeqCst);
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = losing_the_answer_of(&database, || {
        a.process(rekey, Transport::WebSocket, Some(7))
    });
    assert_eq!(answered.uid, Some(uid), "not known: it keeps its identity");
    let asked = reads.load(Ordering::SeqCst);
    gate.open();
    let rows = || -> Vec<String> {
        test.rows("SELECT instance_uid FROM agents")
            .into_iter()
            .flatten()
            .flatten()
            .collect()
    };
    until("the move landed", || {
        rows().first().is_some_and(|row| *row != uid.to_string())
    });
    until("its notification's read back tried", || {
        reads.load(Ordering::SeqCst) > asked
    });
    let new = InstanceUid::parse(&rows()[0]).expect("a uid");
    (a, failing, uid, new, runtime)
}

/// The held identities of `a`.
fn held_by(a: &AppState) -> Vec<String> {
    a.snapshot().into_iter().map(|v| v.instance_uid).collect()
}

/// A re-key whose read back fails at its own notification too keeps the Agent and its session
/// under the old identity, and is read back again until it holds: a session that ended
/// meanwhile has its disconnect written to the row the move landed in, though a batch wrote
/// it to the old row before, and the next report
/// under the old identity is assigned the new one.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_rekey_whose_read_back_fails_at_its_notification_keeps_the_agent_until_it_holds() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let (a, failing, uid, new, _runtime) = rekey_unknown_after_it_landed(&test);
    assert_eq!(
        held_by(&a),
        [uid.to_string()],
        "kept under the old identity"
    );
    assert!(a.take_forgotten(7).is_empty(), "the session is not ended");
    a.mark_disconnected(&[uid], 7);
    // A batch while the move is not known writes the disconnect to the old row, which is gone.
    a.write_presence(LEASE_A).expect("A's batch");
    failing.store(false, Ordering::SeqCst);
    until("read back again until it held", || {
        held_by(&a) == [new.to_string()]
    });
    a.write_presence(LEASE_A).expect("A's batch");
    assert!(
        stored_presence(&test, &new).starts_with("none false"),
        "the disconnect is written to the new row: {}",
        stored_presence(&test, &new)
    );
    let next = a.process(report(&uid, 3), Transport::WebSocket, Some(8));
    assert_eq!(next.uid, Some(new), "assigned the identity it moved to");
    let rows: Vec<String> = test
        .rows("SELECT instance_uid FROM agents")
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    assert_eq!(rows, [new.to_string()], "one row throughout");
}

/// A report whose write finds the old row gone, while the re-key that moved it is not known,
/// keeps the Agent and its session and the pending re-key, and creates nothing; once the
/// store answers, the next report is assigned the new identity.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_report_that_finds_the_old_row_gone_keeps_a_rekey_not_known() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let (a, failing, uid, new, _runtime) = rekey_unknown_after_it_landed(&test);
    let mut moved = report(&uid, 3);
    moved.agent_description = Some(AgentDescription::default());
    let answered = a.process(moved, Transport::WebSocket, Some(7));
    assert_eq!(answered.uid, Some(uid), "the connection still carries it");
    assert_eq!(
        held_by(&a),
        [uid.to_string()],
        "kept under the old identity"
    );
    assert!(a.take_forgotten(7).is_empty(), "the session is not ended");
    failing.store(false, Ordering::SeqCst);
    let next = a.process(report(&uid, 4), Transport::WebSocket, Some(7));
    assert_eq!(next.uid, Some(new), "assigned the identity it moved to");
    a.write_presence(LEASE_A).expect("A's batch");
    let rows: Vec<String> = test
        .rows("SELECT instance_uid FROM agents")
        .into_iter()
        .flatten()
        .flatten()
        .collect();
    assert_eq!(rows, [new.to_string()], "one row, under the new identity");
    assert_eq!(held_by(&a), [new.to_string()]);
}

/// The read back of a take still in flight waits for it: an Agent whose take's answer was lost
/// and that disconnected has its disconnect written under the count that take commits, so the
/// row names no holder once the batch ran.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn the_read_back_of_a_take_waits_for_a_take_still_in_flight() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, _b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x2b; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    // A takes it on a new connection, and the take's call gives up before the take is
    // written, which commits after A read its row back.
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 2), Transport::WebSocket, Some(8));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    a.mark_disconnected(&[uid], 8);
    let gate = test.gate(0x28_0005);
    std::thread::scope(|scope| {
        let in_flight = scope.spawn(|| {
            test.sql(&format!(
                "BEGIN; UPDATE agents SET connected = true, holder = '{LEASE_A}', \
                 takes = takes + 1 WHERE instance_uid = '{uid}'; \
                 SELECT pg_advisory_lock_shared({}); COMMIT;",
                0x28_0005
            ));
        });
        until("the take holding the row", || test.waits_for(0x28_0005));
        let batch = scope.spawn(|| a.write_presence(LEASE_A));
        until("A's batch waiting for the take, or done", || {
            batch.is_finished() || test.sessions("wait_event IN ('transactionid', 'tuple')") > 0
        });
        gate.open();
        in_flight.join().expect("the take's thread");
        batch
            .join()
            .expect("the batch's thread")
            .expect("A's batch");
    });
    assert_eq!(stored_presence(&test, &uid), "none false 2");
}

/// A batch held between its commit and its answers, while the Agent is forgotten through B,
/// comes back through B and reconnects to A, which takes it again, leaves the newer take's count kept, though
/// the record counts from the start again and the batch answered a greater one: the Agent's
/// goodbye is then written.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_batch_answered_after_a_newer_take_keeps_that_takes_count() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x79; 16]);
    for conn in [1, 2] {
        a.process(report(&uid, conn), Transport::WebSocket, Some(conn));
        a.mark_disconnected(&[uid], conn);
    }
    a.process(report(&uid, 3), Transport::WebSocket, Some(3));
    next_millisecond();
    a.process(report(&uid, 4), Transport::WebSocket, Some(3));
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 3"));
    let (again, through) = (a.clone(), b.clone());
    *hooks.after_presence.lock().expect("hook lock") = Some(Box::new(move || {
        assert!(through.forget_agent(&uid).is_ok(), "forgotten through B");
        through.process(report(&uid, 1), Transport::WebSocket, Some(5));
        again.mark_disconnected(&[uid], 3);
        again.process(report(&uid, 2), Transport::WebSocket, Some(6));
    }));
    a.write_presence(LEASE_A).expect("A's batch");
    assert!(
        hooks.after_presence.lock().expect("hook lock").is_none(),
        "the take came before the answers"
    );
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 2"));
    a.mark_disconnected(&[uid], 6);
    a.write_presence(LEASE_A).expect("A's next batch");
    assert_eq!(stored_presence(&test, &uid), "none false 2", "the goodbye");
}

/// An Agent that A took and that B took since does not name A after A's batch: neither once B
/// wrote its disconnect, before A heard of the take, nor while B, whose lease is not live,
/// still names itself; A stops carrying both when it hears of the takes.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_batch_names_its_instance_over_no_take_counted_since_its_own() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, _hooks) = hooked_pair(&database);
    let (gone, dead) = (InstanceUid([0x7a; 16]), InstanceUid([0x7b; 16]));
    for (conn, uid) in [(7, gone), (8, dead)] {
        a.process(report(&uid, 1), Transport::WebSocket, Some(conn));
    }
    next_millisecond();
    // Heartbeats A has not written yet, then the Agents move to B.
    for (conn, uid) in [(7, gone), (8, dead)] {
        a.process(report(&uid, 2), Transport::WebSocket, Some(conn));
        b.process(report(&uid, 3), Transport::WebSocket, Some(9));
    }
    b.mark_disconnected(&[gone], 9);
    b.write_presence(LEASE_B).expect("B's batch");
    assert_eq!(stored_presence(&test, &gone), "none false 2");
    assert_eq!(stored_presence(&test, &dead), format!("{LEASE_B} true 2"));

    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(
        stored_presence(&test, &gone),
        "none false 2",
        "B's goodbye stays"
    );
    assert_eq!(
        stored_presence(&test, &dead),
        format!("{LEASE_B} true 2"),
        "B's take stays"
    );
    a.catch_up().expect("A hears of the takes");
    for uid in [gone, dead] {
        assert!(!view(&a, &uid).connected, "A no longer carries {uid}");
    }
}

/// An Agent that disconnected under a lease A then lost has its record flushed at A's
/// shutdown, whether or not A wrote a batch under its new lease: the count of takes outlives
/// the lease it was answered under.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn an_agent_disconnected_under_a_lost_lease_is_flushed_at_shutdown() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let a = on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    );
    let (lease, leases) = tokio::sync::watch::channel(Some(LEASE_A.to_string()));
    a.serve_under(leases);
    let uid = InstanceUid([0x7c; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.process(report(&uid, 2), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    let renewed = "00000000-0000-7000-8000-0000000000aa";
    lease.send_replace(Some(renewed.to_string()));
    let sequence = || {
        test.rows(&format!(
            "SELECT sequence_num::text FROM agents WHERE instance_uid = '{uid}'"
        ))
    };
    let forget = || {
        test.sql(&format!(
            "UPDATE agents SET sequence_num = 0 WHERE instance_uid = '{uid}'"
        ));
    };

    forget();
    a.flush_agents();
    assert_eq!(
        sequence(),
        [[Some("2".to_string())]],
        "flushed before a batch"
    );
    forget();
    a.write_presence(renewed)
        .expect("A's batch under its new lease");
    a.flush_agents();
    assert_eq!(sequence(), [[Some("2".to_string())]], "and after one");
}

/// An Agent whose row named another holder when A's batch read it, and that connected to A
/// again before the batch went on, with that take's answer lost too, and disconnected, stays
/// unsure: A's next batch reads it again and writes its goodbye.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn an_agent_taken_again_after_the_batch_read_its_row_is_read_again() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x7d; 16]);
    hooks.losing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    b.process(report(&uid, 2), Transport::WebSocket, Some(9));
    a.mark_disconnected(&[uid], 7);
    let again = a.clone();
    *hooks.after_takes.lock().expect("hook lock") = Some(Box::new(move || {
        again.process(report(&uid, 3), Transport::WebSocket, Some(8));
        again.mark_disconnected(&[uid], 8);
    }));
    a.write_presence(LEASE_A).expect("A's batch");
    hooks.losing_takes.store(false, Ordering::SeqCst);
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 3"));
    a.write_presence(LEASE_A).expect("A's next batch");
    assert_eq!(stored_presence(&test, &uid), "none false 3", "the goodbye");
}

/// Writes a live lease of `instance_id`, which the presence batches then read as live.
fn live_lease(test: &crate::stores::postgres::testing::TestDatabase, instance_id: &str) {
    test.sql(&format!(
        "INSERT INTO leases (instance_id, host, must_be_alone, taken_at, renewed_at, expires_at) \
         VALUES ('{instance_id}', 'b', false, now(), now(), now() + interval '1 hour')"
    ));
}

/// An Agent that B took and disconnected, which then connects to A again with a take that is
/// not written, is named by A's next batch: a take that failed leaves A no count, so the batch
/// takes back a row no instance holds whatever its count, and A, which carries the Agent, is
/// named.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_connect_whose_take_was_not_written_is_named_by_the_next_batch() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x91; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    b.process(report(&uid, 2), Transport::WebSocket, Some(9));
    b.mark_disconnected(&[uid], 9);
    b.write_presence(LEASE_B).expect("B's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 2");
    a.catch_up().expect("A hears of the take");
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 3), Transport::WebSocket, Some(8));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    assert!(view(&a, &uid).connected, "A carries it");
    assert_eq!(
        stored_presence(&test, &uid),
        "none false 2",
        "the take is not written"
    );
    a.write_presence(LEASE_A).expect("A's batch");
    a.write_presence(LEASE_A).expect("A's next batch");
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 3"));
}

/// An Agent whose take on A was not written, and that disconnected before A's next batch, has
/// its last record written by A's shutdown flush: the batch read a row that names no holder
/// and no take since, so what A heard of it last is the newest.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn the_shutdown_flush_writes_an_agent_whose_take_was_not_written() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, _b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x92; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 2), Transport::WebSocket, Some(8));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    a.mark_disconnected(&[uid], 8);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(
        stored_presence(&test, &uid),
        "none false 1",
        "the take is not written"
    );
    test.sql(&format!(
        "UPDATE agents SET sequence_num = 0 WHERE instance_uid = '{uid}'"
    ));
    a.flush_agents();
    assert_eq!(
        test.rows(&format!(
            "SELECT sequence_num::text FROM agents WHERE instance_uid = '{uid}'"
        )),
        [[Some("2".to_string())]],
        "the last record is written"
    );
}

/// An Agent whose take on A was not written, that B took and let go before A's next batch
/// read the row, keeps what B flushed of it at A's shutdown flush: the row names no holder,
/// but B's take counted since the one A was answered.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn the_shutdown_flush_of_a_lost_take_keeps_a_take_counted_since() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x93; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 2), Transport::WebSocket, Some(8));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    a.mark_disconnected(&[uid], 8);
    b.process(report(&uid, 5), Transport::WebSocket, Some(9));
    b.mark_disconnected(&[uid], 9);
    b.write_presence(LEASE_B).expect("B's batch");
    b.flush_agents();
    assert_eq!(stored_presence(&test, &uid), "none false 2");
    a.write_presence(LEASE_A).expect("A's batch");
    a.flush_agents();
    assert_eq!(
        test.rows(&format!(
            "SELECT sequence_num::text FROM agents WHERE instance_uid = '{uid}'"
        )),
        [[Some("5".to_string())]],
        "B's record stays"
    );
}

/// An Agent first heard on A, whose record A created and whose take was not written, and that
/// disconnected before A's next batch, has its last record written by A's shutdown flush: the
/// record counted no take when A created it.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn the_shutdown_flush_writes_an_agent_created_here_whose_take_was_not_written() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, _b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x94; 16]);
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    a.process(report(&uid, 2), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(
        stored_presence(&test, &uid),
        "none false 0",
        "the take is not written"
    );
    test.sql(&format!(
        "UPDATE agents SET sequence_num = 0 WHERE instance_uid = '{uid}'"
    ));
    a.flush_agents();
    assert_eq!(
        test.rows(&format!(
            "SELECT sequence_num::text FROM agents WHERE instance_uid = '{uid}'"
        )),
        [[Some("2".to_string())]],
        "the last record is written"
    );
}

/// An Agent that B carried and wrote the disconnect of, and that A then carried with a take that
/// was not written, keeps what A wrote of it at B's shutdown flush: the row names no holder at
/// the count B was answered, but holds the higher sequence number of A's newer record.
/// Verifies: SRV-fleet-record-agents-hosts
#[test]
fn the_shutdown_flush_keeps_a_newer_carriers_record_whose_take_was_not_written() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x95; 16]);
    b.process(report(&uid, 1), Transport::WebSocket, Some(9));
    b.mark_disconnected(&[uid], 9);
    b.write_presence(LEASE_B).expect("B's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    hooks.failing_takes.store(true, Ordering::SeqCst);
    let mut newer = report(&uid, 2);
    newer.health = Some(hivevm_opamp::proto::ComponentHealth {
        healthy: true,
        status: "running".to_string(),
        ..Default::default()
    });
    a.process(newer, Transport::WebSocket, Some(7));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    assert_eq!(
        stored_presence(&test, &uid),
        "none false 1",
        "A's take is not written, and its report takes nothing"
    );
    let stored = || {
        test.rows(&format!(
            "SELECT sequence_num::text, (health IS NOT NULL)::text FROM agents \
             WHERE instance_uid = '{uid}'"
        ))
    };
    assert_eq!(
        stored(),
        [[Some("2".to_string()), Some("true".to_string())]],
        "A wrote its report"
    );
    b.flush_agents();
    assert_eq!(
        stored(),
        [[Some("2".to_string()), Some("true".to_string())]],
        "A's newer record stays"
    );
}

/// An Agent another instance with a live lease holds is not taken by a report of A, whose take
/// was not written: the report is written, and the holder and its count stay. The holder's
/// shutdown flush, as it stops, writes no lower sequence number over A's report.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_report_whose_take_was_not_written_takes_no_agent_a_live_instance_holds() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    live_lease(&test, LEASE_B);
    let uid = InstanceUid([0x96; 16]);
    b.process(report(&uid, 1), Transport::WebSocket, Some(9));
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_B} true 1"));
    hooks.failing_takes.store(true, Ordering::SeqCst);
    let mut newer = report(&uid, 2);
    newer.health = Some(hivevm_opamp::proto::ComponentHealth {
        healthy: true,
        ..Default::default()
    });
    a.process(newer, Transport::WebSocket, Some(7));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_B} true 1"));
    let stored = || {
        test.rows(&format!(
            "SELECT sequence_num::text FROM agents WHERE instance_uid = '{uid}'"
        ))
    };
    assert_eq!(stored(), [[Some("2".to_string())]], "A's report is written");
    b.flush_agents();
    assert_eq!(
        stored(),
        [[Some("2".to_string())]],
        "B's flush writes no older sequence number over A's report"
    );
}

/// The sequence number and health stored of `uid`, as text.
fn stored_report(
    test: &crate::stores::postgres::testing::TestDatabase,
    uid: &InstanceUid,
) -> Vec<Vec<Option<String>>> {
    test.rows(&format!(
        "SELECT sequence_num::text, (health IS NOT NULL)::text FROM agents \
         WHERE instance_uid = '{uid}'"
    ))
}

/// The report of `uid` with `sequence_num` and a health.
fn healthy_report(uid: &InstanceUid, sequence_num: u64) -> AgentToServer {
    let mut healthy = report(uid, sequence_num);
    healthy.health = Some(hivevm_opamp::proto::ComponentHealth {
        healthy: true,
        ..Default::default()
    });
    healthy
}

/// An Agent that B carried up to a high sequence number and wrote the disconnect of, that
/// started again and is carried by A with a take that was not written, has A's record again at
/// A's next report, though B's shutdown flush wrote its older record over A's: A, answered no
/// count for the Agent, writes every report of it.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn a_record_an_older_flush_wrote_over_a_restarted_agent_heals_at_its_next_report() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x98; 16]);
    b.process(report(&uid, 50), Transport::WebSocket, Some(9));
    b.mark_disconnected(&[uid], 9);
    b.write_presence(LEASE_B).expect("B's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(healthy_report(&uid, 1), Transport::WebSocket, Some(7));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    assert_eq!(
        stored_report(&test, &uid),
        [[Some("1".to_string()), Some("true".to_string())]],
        "A wrote its report"
    );
    b.flush_agents();
    assert_eq!(
        stored_report(&test, &uid),
        [[Some("50".to_string()), Some("false".to_string())]],
        "B's flush finds no holder, its count, and a lower sequence number"
    );
    a.process(report(&uid, 2), Transport::WebSocket, Some(7));
    assert_eq!(
        stored_report(&test, &uid),
        [[Some("2".to_string()), Some("true".to_string())]],
        "A's next report writes A's record again"
    );
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(
        stored_presence(&test, &uid),
        format!("{LEASE_A} true 2"),
        "the batch takes the Agent and answers a count"
    );
    a.process(report(&uid, 3), Transport::WebSocket, Some(7));
    let sequence = || {
        test.rows(&format!(
            "SELECT sequence_num::text FROM agents WHERE instance_uid = '{uid}'"
        ))
    };
    assert_eq!(
        sequence(),
        [[Some("3".to_string())]],
        "no digest was kept before"
    );
    test.sql(&format!(
        "UPDATE agents SET sequence_num = 0 WHERE instance_uid = '{uid}'"
    ));
    a.process(report(&uid, 4), Transport::WebSocket, Some(7));
    assert_eq!(
        sequence(),
        [[Some("0".to_string())]],
        "with a count, a report that changes nothing durable writes nothing"
    );
}

/// An Agent that B, stopping, still holds with a live lease, that started again and is carried
/// by A with a take that was not written, has A's record again at A's next report, though B's
/// shutdown flush wrote its older record over A's.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn a_record_a_stopping_holders_flush_wrote_over_a_restarted_agent_heals_at_its_next_report() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    live_lease(&test, LEASE_B);
    let uid = InstanceUid([0x99; 16]);
    b.process(report(&uid, 50), Transport::WebSocket, Some(9));
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_B} true 1"));
    hooks.failing_takes.store(true, Ordering::SeqCst);
    a.process(healthy_report(&uid, 1), Transport::WebSocket, Some(7));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    b.flush_agents();
    assert_eq!(
        stored_report(&test, &uid),
        [[Some("50".to_string()), Some("false".to_string())]],
        "B's flush, holding the row, finds a lower sequence number"
    );
    a.process(report(&uid, 2), Transport::WebSocket, Some(7));
    assert_eq!(
        stored_report(&test, &uid),
        [[Some("2".to_string()), Some("true".to_string())]],
        "A's next report writes A's record again"
    );
}

/// An Agent A carried, that was forgotten through B and created again there, and that A then
/// carries with a take that was not written, keeps what A wrote of it at B's shutdown flush:
/// the count B was answered of the record created again is the one stored, but the row holds
/// the higher sequence number of A's report.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn the_shutdown_flush_keeps_a_newer_carriers_record_after_a_record_created_again() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, hooks) = hooked_pair(&database);
    let uid = InstanceUid([0x97; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    assert!(b.forget_agent(&uid).is_ok(), "forgotten through B");
    b.process(report(&uid, 1), Transport::WebSocket, Some(9));
    b.mark_disconnected(&[uid], 9);
    b.write_presence(LEASE_B).expect("B's batch");
    assert_eq!(
        stored_presence(&test, &uid),
        "none false 1",
        "created again"
    );
    hooks.failing_takes.store(true, Ordering::SeqCst);
    let mut newer = report(&uid, 2);
    newer.health = Some(hivevm_opamp::proto::ComponentHealth {
        healthy: true,
        ..Default::default()
    });
    a.process(newer, Transport::WebSocket, Some(8));
    hooks.failing_takes.store(false, Ordering::SeqCst);
    b.flush_agents();
    assert_eq!(
        test.rows(&format!(
            "SELECT sequence_num::text, (health IS NOT NULL)::text FROM agents \
             WHERE instance_uid = '{uid}'"
        )),
        [[Some("2".to_string()), Some("true".to_string())]],
        "A's newer record stays"
    );
}

/// An Agent whose take was written under A's old lease and whose answer was lost is named by
/// A's batch under its new lease: A keeps no count from before the lost take to refuse it with.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_lost_take_under_an_old_lease_is_named_by_the_batch_under_the_new_one() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let losing = hooked.losing_takes.clone();
    let a = on_postgres(&database, Box::new(hooked));
    let (lease, leases) = tokio::sync::watch::channel(Some(LEASE_A.to_string()));
    a.serve_under(leases);
    let uid = InstanceUid([0x93; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    a.mark_disconnected(&[uid], 7);
    a.write_presence(LEASE_A).expect("A's batch");
    assert_eq!(stored_presence(&test, &uid), "none false 1");
    losing.store(true, Ordering::SeqCst);
    a.process(report(&uid, 2), Transport::WebSocket, Some(8));
    losing.store(false, Ordering::SeqCst);
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 2"));
    let renewed = "00000000-0000-7000-8000-0000000000aa";
    lease.send_replace(Some(renewed.to_string()));
    a.write_presence(renewed)
        .expect("A's batch under its new lease");
    assert_eq!(stored_presence(&test, &uid), format!("{renewed} true 3"));
}

/// A batch never names its instance over a live take whose count equals its own: an Agent
/// forgotten through B and created again there counts its takes from the start, and A, which
/// has not heard of the forget, writes nothing of it.
/// Verifies: SRV-fleet-record-agents-hosts, SRV-peer-is-host-or-certificate
#[test]
fn a_batch_never_names_its_instance_over_a_live_take_of_a_record_created_again() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let (a, b, _hooks) = hooked_pair(&database);
    live_lease(&test, LEASE_B);
    let uid = InstanceUid([0x92; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    next_millisecond();
    a.process(report(&uid, 2), Transport::WebSocket, Some(7));
    assert!(b.forget_agent(&uid).is_ok(), "forgotten through B");
    b.process(report(&uid, 1), Transport::WebSocket, Some(9));
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_B} true 1"));
    a.write_presence(LEASE_A)
        .expect("A's batch before it hears of the forget");
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_B} true 1"));
}

/// A batch that meets a change of lease between its commit and its answers keeps the counts
/// it was answered: the Agent it named anew under the lease before is named again under the
/// next one. Each batch takes back the row its instance's previous lease, now not live, holds
/// under the count it was answered.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_batch_that_meets_a_change_of_lease_keeps_the_counts_it_was_answered() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_presence = hooked.after_presence.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    let (lease, leases) = tokio::sync::watch::channel(Some(LEASE_A.to_string()));
    a.serve_under(leases);
    let (uid, other) = (InstanceUid([0x94; 16]), InstanceUid([0x95; 16]));
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    assert_eq!(stored_presence(&test, &uid), format!("{LEASE_A} true 1"));
    let (second, third) = (
        "00000000-0000-7000-8000-0000000000a2",
        "00000000-0000-7000-8000-0000000000a3",
    );
    lease.send_replace(Some(second.to_string()));
    // Between the batch's commit and its answers the lease changes again, and a connect is
    // taken under the new one.
    let again = a.clone();
    *after_presence.lock().expect("hook lock") = Some(Box::new(move || {
        lease.send_replace(Some(third.to_string()));
        again.process(report(&other, 1), Transport::WebSocket, Some(8));
    }));
    a.write_presence(second)
        .expect("A's batch under its second lease");
    assert_eq!(stored_presence(&test, &uid), format!("{second} true 2"));
    a.write_presence(third)
        .expect("A's batch under its third lease");
    assert_eq!(stored_presence(&test, &uid), format!("{third} true 3"));
}

/// An instance whose take of an Agent another instance's take overtakes before it holds the
/// Agent in memory stops carrying it once it hears of that take: hearing of it waits for the
/// report under way here, so it reads the holder after this instance holds the Agent, and the
/// newest connection keeps the Agent.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn an_instance_whose_take_is_overtaken_before_it_holds_the_agent_stops_carrying_it() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_take = hooked.after_take.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let b = Arc::new(on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    ));
    b.serve_under(tokio::sync::watch::channel(Some(LEASE_B.to_string())).1);
    let uid = InstanceUid([0x94; 16]);
    b.process(report(&uid, 1), Transport::WebSocket, Some(3));

    // A's take commits; then B takes the Agent again, and A hears of it while its report has
    // not yet taken the Agent into what it holds.
    let (heard, hearing) = std::sync::mpsc::channel();
    let waits_before = a.agent_lock_waits();
    let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let (a, b, finished) = (Arc::downgrade(&a), b.clone(), finished.clone());
        *after_take.lock().expect("hook lock") = Some(Box::new(move || {
            // The Agent's connection to B closed, and it opens another to B.
            b.mark_disconnected(&[uid], 3);
            b.process(report(&uid, 2), Transport::WebSocket, Some(4));
            let a = a.upgrade().expect("A");
            let (on_a, done) = (a.clone(), finished.clone());
            std::thread::spawn(move || {
                let read = on_a.release_taken(&HashSet::from([uid]));
                done.store(true, Ordering::SeqCst);
                let _ = heard.send(read);
            });
            // Hearing waits for this report, or is done before it goes on.
            until("A hears of B's take", || {
                a.agent_lock_waits() > waits_before || finished.load(Ordering::SeqCst)
            });
        }));
    }
    a.process(report(&uid, 2), Transport::WebSocket, Some(7));
    hearing
        .recv_timeout(Duration::from_secs(30))
        .expect("A heard of the take")
        .expect("A read the holder");
    assert!(!view(&a, &uid).connected, "A no longer carries it");
    assert!(
        stored_presence(&test, &uid).starts_with(&format!("{LEASE_B} true")),
        "B holds it: {}",
        stored_presence(&test, &uid)
    );
}

/// What another instance commits to a new Agent's record between its creation here and the
/// end of the report that created it is taken into what this instance holds when it hears of
/// it: the record is held from its creation on, so the take-up finds it, and the report goes
/// on from it rather than from a record of its own. A label is what such a commit can carry:
/// a rollout then releases nothing and a restart is refused, since the record names neither a
/// description nor a capability before the report that created it is written, and what is
/// held agrees with the store on all three.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn what_another_instance_commits_to_a_new_agent_while_its_report_runs_is_held() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_take = hooked.after_take.clone();
    let blobs = tempfile::tempdir().expect("blobs");
    let a = Arc::new(delivering_on(&database, Box::new(hooked), blobs.path()));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let b = Arc::new(delivering_on(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
        blobs.path(),
    ));
    aim_at_the_early_ring(&b);
    let uid = InstanceUid([0x98; 16]);
    {
        let (a, b) = (Arc::downgrade(&a), b.clone());
        *after_take.lock().expect("hook lock") = Some(Box::new(move || {
            // The record is committed; B labels it, rolls its Deployment out to it and asks
            // it to restart, and A hears of it before its report holds the Agent.
            label(&b, &uid, &[("ring", "early")]);
            b.rollout_to_agent(&uid, None)
                .expect("the rollout through B");
            assert!(
                matches!(b.request_restart(&uid), Err(RestartError::NoCapability)),
                "a restart is refused before the record names its capabilities"
            );
            let a = a.upgrade().expect("A");
            a.take_up_agents(&HashSet::from([uid]))
                .expect("A takes it up");
        }));
    }
    let created = a.process(restartable(&uid, 1), Transport::WebSocket, Some(7));
    assert_eq!(created.uid, Some(uid));
    let stored = crate::stores::postgres::PgAgentStore::new(database.clone())
        .get(&uid)
        .expect("read")
        .expect("stored");
    let held = view(&a, &uid);
    assert_eq!(held.labels, stored.labels, "the label is held");
    assert_eq!(held.labels.get("ring").map(String::as_str), Some("early"));
    assert_eq!(
        held.assigned_deployment,
        stored
            .assignment
            .map(|assignment| assignment.deployment)
            .unwrap_or_default(),
        "the assignment held is the one stored"
    );
    assert!(!stored.restart_pending && created.reply.command.is_none());
}

/// A new Agent's record is held from its creation on but not carried until its report holds
/// it: a presence batch run meanwhile writes nothing of it, and the Agent is not connected
/// here until the report ends.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_new_agents_record_is_held_from_its_creation_but_not_carried_before_its_report_ends() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_take = hooked.after_take.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let uid = InstanceUid([0x9d; 16]);
    let (looked, look) = std::sync::mpsc::channel();
    {
        let a = Arc::downgrade(&a);
        *after_take.lock().expect("hook lock") = Some(Box::new(move || {
            let a = a.upgrade().expect("A");
            let held = in_memory(&a, &uid, |record| (record.connected, record.owner));
            let _ = looked.send((held, a.write_presence(LEASE_A)));
        }));
    }
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    let (held, batch) = look.recv_timeout(Duration::from_secs(30)).expect("looked");
    assert_eq!(held, Some((false, None)), "held, not carried");
    assert_eq!(batch, Ok(0), "no presence written of it");
    assert!(view(&a, &uid).connected, "carried once the report ends");
}

/// A new Agent's report that the host register refuses leaves no record, neither stored nor
/// held: the record its creation made goes from both.
/// Verifies: SRV-peer-is-host-or-certificate
#[test]
fn a_new_agents_report_the_register_refuses_leaves_no_record_held_or_stored() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let probe = hooked.probe.clone();
    let a = on_postgres(&database, Box::new(hooked));
    let b = Arc::new(on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    ));
    let uid = InstanceUid([0x99; 16]);
    let subject = fleet_server::trust::revocation::SubjectValues::default;
    {
        // Before A creates the record, B binds the Agent to another host, and its record is
        // forgotten again, the binding staying: A's creation goes ahead, and the register
        // then refuses the report.
        let armed = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let sql = test.sql_runner();
        *probe.lock().expect("hook lock") = Some(Arc::new(move |call, named| {
            if call != "create_within"
                || named != Some(&uid)
                || !armed.swap(false, Ordering::SeqCst)
            {
                return;
            }
            report_over(&b, "h2", subject(), uid, &[]);
            sql(&format!("DELETE FROM agents WHERE instance_uid = '{uid}'"));
        }));
    }
    let refused = report_over(&a, "h1", subject(), uid, &[]);
    assert_eq!(refused.uid, None, "refused");
    assert!(in_memory(&a, &uid, |_| ()).is_none(), "not held");
    assert!(
        test.rows(&format!(
            "SELECT instance_uid FROM agents WHERE instance_uid = '{uid}'"
        ))
        .is_empty(),
        "not stored"
    );
}

/// A re-key an Agent asked for that a read again finds made before the report holds the Agent
/// under its new identity keeps the Agent: the move is pending until then, so the read again
/// reads it back and moves what is held, and the session goes on, its labels with it.
/// Verifies: SRV-peer-is-host-or-certificate, SRV-fleet-record-agents-hosts
#[test]
fn a_rekey_a_read_again_finds_before_the_report_holds_it_keeps_the_agent() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.open();
    let hooked = Hooked::new(Box::new(crate::stores::postgres::PgAgentStore::new(
        database.clone(),
    )));
    let after_rekey = hooked.after_rekey.clone();
    let a = Arc::new(on_postgres(&database, Box::new(hooked)));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    let uid = InstanceUid([0x99; 16]);
    a.process(report(&uid, 1), Transport::WebSocket, Some(7));
    label(&a, &uid, &[("tier", "edge")]);
    {
        let on = Arc::downgrade(&a);
        *after_rekey.lock().expect("hook lock") = Some(Box::new(move || {
            // As on a notice naming it. A catch-up cannot come here: it waits for the
            // Agent's own lock, which the report holds.
            on.upgrade()
                .expect("A")
                .take_up_agents(&HashSet::from([uid]))
                .expect("read again");
        }));
    }
    let mut rekey = report(&uid, 2);
    rekey.flags = AgentToServerFlags::RequestInstanceUid as u64;
    let answered = a.process(rekey, Transport::WebSocket, Some(7));
    let new = answered.uid.expect("carried");
    assert_ne!(new, uid, "re-keyed");
    assert!(a.take_forgotten(7).is_empty(), "its session goes on");
    assert_eq!(view(&a, &new).labels["tier"], "edge", "its labels with it");
}

/// Two instances on one database (opamp-spec v0.21.0): a restart requested through B travels to
/// A, which holds the Agent, with B's identifier; what A sends and what the Agent reports of it
/// shows on both, and a status A takes up of a command B replaced meanwhile writes nothing.
/// Verifies: SRV-fleet-record-agents-hosts
#[test]
fn a_command_requested_on_one_instance_is_sent_and_followed_on_the_other() {
    let Some(test) = crate::stores::postgres::testing::TestDatabase::named() else {
        return;
    };
    let database = test.shared();
    let a = Arc::new(on_postgres(
        &database,
        Box::new(crate::stores::postgres::PgAgentStore::new(database.clone())),
    ));
    a.serve_under(tokio::sync::watch::channel(Some(LEASE_A.to_string())).1);
    // B on a connection of its own: an instance takes up no notice of its own.
    let other = test.shared();
    let b = on_postgres(
        &other,
        Box::new(crate::stores::postgres::PgAgentStore::new(other.clone())),
    );
    b.serve_under(tokio::sync::watch::channel(Some(LEASE_B.to_string())).1);
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let following = {
        let _entered = runtime.enter();
        crate::instance::follow(&database, a.clone(), None)
    };
    until("the first read once listening", || following.reads() > 0);
    let uid = InstanceUid([0x3c; 16]);
    let mut first = restartable(&uid, 1);
    first.capabilities |= hivevm_opamp::proto::AgentCapabilities::ReportsCommandStatus as u64;
    a.process(first.clone(), Transport::WebSocket, Some(1));
    let state_on = |state: &AppState| {
        state
            .agent_view(&uid)
            .expect("view")
            .and_then(|view| view.last_command)
            .map(|command| (command.id, command.state, command.error))
    };

    let Ok(id) = b.request_restart(&uid) else {
        panic!("requested on B")
    };
    until("A took up the request", || {
        in_memory(&a, &uid, |record| record.restart_pending).unwrap_or(false)
    });
    let sent = a.restart_command_for(&uid, 1).expect("sent by A");
    let wire = uuid::Uuid::parse_str(&id)
        .expect("uuid")
        .as_bytes()
        .to_vec();
    assert_eq!(
        sent.command.expect("command").command_id,
        wire,
        "B's identifier"
    );
    for state in [&*a, &b] {
        assert_eq!(
            state_on(state),
            Some((id.clone(), "sent".to_string(), String::new()))
        );
    }

    let status = |sequence_num, state: hivevm_opamp::proto::CommandStatuses, error: &str| {
        let mut msg = first.clone();
        msg.sequence_num = sequence_num;
        msg.agent_description = None;
        msg.command_status = Some(hivevm_opamp::proto::CommandStatus {
            command_id: wire.clone(),
            r#type: hivevm_opamp::proto::CommandType::Restart as i32,
            status: state as i32,
            error_message: error.to_string(),
        });
        msg
    };
    a.process(
        status(2, hivevm_opamp::proto::CommandStatuses::Executing, ""),
        Transport::WebSocket,
        Some(1),
    );
    for state in [&*a, &b] {
        assert_eq!(
            state_on(state),
            Some((id.clone(), "executing".to_string(), String::new()))
        );
    }

    // B replaces the command; the end of the old one, reported late on A, writes nothing over it.
    let Ok(newer) = b.request_restart(&uid) else {
        panic!("requested again")
    };
    a.process(
        status(
            3,
            hivevm_opamp::proto::CommandStatuses::Failed,
            "no process",
        ),
        Transport::WebSocket,
        Some(1),
    );
    for state in [&*a, &b] {
        assert_eq!(
            state_on(state).map(|(id, state, _)| (id, state)),
            Some((newer.clone(), "queued".to_string()))
        );
    }
}
