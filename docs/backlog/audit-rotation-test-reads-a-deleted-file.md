# The audit rotation test reads a file the rotation has just deleted

**Kind:** defect.

**Observed.** On 2026-12-06 a `scripts/check-all.sh` run on the design revision's commit (only
documentation changed) failed in
`a_rotation_counts_once_signed_and_a_forged_one_does_not` of
`crates/fleet-server/tests/audit_checkpoints.rs`: its helper `lines` panicked with "cannot read
…/audit/audit-1.jsonl: No such file or directory". Thirty runs of the test alone passed, and the
next run of `check-all` passed too.

**Where.** The helper `lines` lists the record's files with `fleet_server::fs::audit_files` and
then reads each with `audit_lines`. The closure `rotated_then_signed`, polled by `until` while the
log is still writing, can list `audit-1.jsonl` just before the rotation deletes the oldest file,
and then fail to read it. The wait asks a question the running log can answer only between two
of its steps. A fix would read the record only through a call that holds against a concurrent
rotation, or treat a file gone between listing and reading as not yet rotated and poll again.
The test stands for SEC-append-only-audit-record; the product's own reader of the record may
share the race, which is worth checking.
