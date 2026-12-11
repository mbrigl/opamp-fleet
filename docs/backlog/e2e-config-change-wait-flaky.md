# An end-to-end test of a configuration change timed out once on a wait

**Kind:** defect.

**Observed.** On 2026-12-10 the test
`a_config_change_reaches_both_supervised_agents_over_one_connection` failed after 35.6 s: one
`wait_until` passed its 30 s deadline without its event, after about 5.6 s of progress. The
failure was not reproduced in 9 more runs, including runs with the CPU oversubscribed twice. The
Client's output went to null then, so the cause is unknown. Since commit 225cd40e4 a failure of
this test prints the Client's output, and the output of its supervised programs with it. A flaky
test is a defect and is not retried until green.

**Where.** `crates/fleet-agent/tests/e2e.rs`; the deadline is `WAIT_DEADLINE` in
`crates/fleet-agent/tests/common/mod.rs`.
