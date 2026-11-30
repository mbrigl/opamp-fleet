# A restart forgets the echo of a rolled-back self-update

**Kind:** defect.

**Observed.** The Client echoes the aggregate of a failed self-update only in the process that
reports the outcome. `report_self_update_outcome` in `crates/fleet-agent/src/engine.rs` sets the
echo, and `crates/fleet-agent/src/update/installer.rs` removes `update-outcome.json` once it is
reported. A fresh process starts with an empty `echoed_all_packages_hash`
(`crates/fleet-agent/src/supervisor/agent.rs`, the `Local` it builds). So after any restart of the
previous version, its first report echoes nothing. The Server's gate in `packages_offer`
(`crates/fleet-server/src/fleet/delivery.rs`) then offers the assigned set again. The Client
installs the version that rolled back once more, and it rolls back again.

[CLT-self-update-retries-once](../adr/CLT-self-update-retries-once.md) closes this only while a
retry is unspent: a start that finds one echoes its aggregate. It stays open in three cases:

- `[packages] rollback_retry_secs = 0`;
- a spent retry whose second rollback was final;
- a failure that earns no retry, such as an update that did not take over.

Each restart of the host then costs one more install and rollback, up to the probation deadline.

**Idea.** The Client records the aggregate it echoes for good in its state directory, and a start
echoes it until an offer of another aggregate arrives. The retry file could carry that record,
which needs an amendment of
[CLT-self-update-retries-once §3](../adr/CLT-self-update-retries-once.md).
