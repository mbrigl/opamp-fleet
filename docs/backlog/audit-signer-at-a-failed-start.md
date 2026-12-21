# A Server that fails to start may exit while its audit signer is on the token

**Kind:** defect, small.

**Observed.** The thread `audit-sign` asks the token for its first checkpoint as soon as the audit
record starts. `crates/fleet-server/src/program.rs` ends the process with exit code 1 on several
failures after that, a port that is taken among them, without `AuditLog::close`. SoftHSM2 can crash
a process that exits while a thread is still in its module, so such a start may end with SIGSEGV
instead of exit code 1. The reason is logged before either. An orderly shutdown waits for the
thread. The exits of `crates/fleet-server-ha/src/shared.rs` were not looked at.

**Idea.** End the failed starts after the record was started through one path that closes the record
first, or start the signing only once the listeners are bound.
