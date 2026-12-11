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
against an in-process Server still share the test's runtime. Ten files hold such a Client:
`certificate_renewal_e2e.rs`, `collector_extension_e2e.rs`, `enrolment_e2e.rs`,
`gateway_and_supervisor_e2e.rs`, `http_transport_e2e.rs`, `interop_collector.rs`,
`interop_opamp_go.rs`, `packages_e2e.rs`, `self_update_e2e.rs` and `service_smoke.rs`. Which of
them start the Server on the test's runtime and call a store that syncs to disk was not checked.

**Where.** `crates/fleet-agent/tests/`; the pattern that holds is `spawn_server` and `ServerRuntime`
in `crates/fleet-agent/tests/e2e.rs`.
