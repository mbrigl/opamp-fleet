# Integration tests run their in-process Server on the test's own runtime

**Kind:** defect.

**Observed.** On 2026-12-11 the diagnosis of a flaky test in `crates/fleet-agent/tests/e2e.rs`
found this cause. The test calls the Server's state synchronously: it saves Configurations, labels
Agents and rolls out Deployments. The Deployment store syncs its writes to disk. Under buffered
write load, as from a parallel `cargo` build, one release held the test's thread for 0.1 s to
1.5 s. The Server and the relay ran on the same current-thread runtime and fell silent with it. A
Client with `heartbeat_interval_secs = 1` ends a connection after one second of silence
([API-silent-websocket-is-ended](../adr/API-silent-websocket-is-ended.md)). It reconnects after a
wait drawn from 0 to 30 s, which passes the 30 s deadline of a test's next wait. Since then
`tests/e2e.rs` runs its Server on a runtime of its own.

The other integration tests of `fleet-agent` that start a Client with a heartbeat of one second
against an in-process Server have not moved. Ten files hold such a Client. On 2026-12-11 their
runtimes were these:

- `certificate_renewal_e2e.rs`, `packages_e2e.rs` and `self_update_e2e.rs` run only on the
  current-thread runtime.
- `enrolment_e2e.rs` and `gateway_and_supervisor_e2e.rs` mix both kinds of runtime.
- `collector_extension_e2e.rs`, `http_transport_e2e.rs`, `interop_collector.rs` and
  `interop_opamp_go.rs` run on a multi-thread runtime.
- `service_smoke.rs` has no `#[tokio::test]`.

A multi-thread runtime alone does not cure it. A rollout wakes the Server's session tasks from the
test's thread, and tokio puts a task woken there into that worker's LIFO slot, which no other worker
steals. Which tests call a store that syncs to disk was not checked.

**Where.** `crates/fleet-agent/tests/`; the pattern that holds is `spawn_server` and `ServerRuntime`
in `crates/fleet-agent/tests/e2e.rs`.
