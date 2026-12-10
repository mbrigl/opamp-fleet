# SEC-client-audit-record-chained: The Client keeps a hash-chained record of its own security decisions

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the audit module `crates/fleet-agent/src/observability/audit.rs` and the chain's link in `crates/fleet-core/src/audit_chain.rs`, the places that take a decision this record lists (the self-update in `crates/fleet-agent/src/packages/update/`, package refusals in `crates/fleet-agent/src/packages/mod.rs`, `crates/fleet-agent/src/engine.rs` and `crates/fleet-agent/src/supervisor/agent.rs`, the remote configuration in `crates/fleet-agent/src/reconfigure.rs`, enrolment and renewal in `crates/fleet-agent/src/connection/csr.rs` and `crates/fleet-agent/src/service/enrol.rs`, the raised log level in `crates/fleet-agent/src/observability/logging.rs`, a panic found at start in `crates/fleet-agent/src/service/runtime.rs`), the `audit verify` subcommand in `crates/fleet-agent/src/cli.rs` and `crates/fleet-agent/src/main.rs`, and every document that tells an operator what a Client records about itself

## Context

The Server keeps an append-only audit record. Each entry carries the hash of the one before it, and
`server audit-verify` walks the chain
([SEC-append-only-audit-record](SEC-append-only-audit-record.md)). That record holds what the Server
decides and the package outcomes a Client reports, not the Client's other decisions.

The Client takes security decisions of its own, and only its log tells of them:

- it refuses a package whose signature, version or floor does not hold;
- it rolls a self-update back, or commits it;
- it refuses a remote configuration, or finds the Supervisor set edited at start;
- it enrols, renews its certificate, or raises its log level on the Server's word.

The log rotates and is meant for reading. Nothing in it tells a line removed or changed. After an
incident on a host, nobody can show what the Client decided and in which order.

A host's administrator can rewrite any file the Client writes. A chain on the host cannot stop
that. It makes a partial edit, a removed entry or a cut-off end visible. That is the same bar the
Server's filesystem chain sets without its signed checkpoints.

## Decision

We will keep a hash-chained record of the Client's security decisions in its state directory,
and let `supervisor audit verify` check it.

1. **One entry per decision.** The Client writes an entry for:
   - a package refused, with the check that refused it;
   - a self-update staged, committed, rolled back, retried, or failed;
   - a remote configuration refused, and a Supervisor set found edited at start;
   - an enrolment completed, a certificate renewed, and a renewal refused;
   - a log level raised by the Server, and its fall back;
   - a panic found at start.
2. **What an entry holds.**
   - `seq`, a counter from 1 that never repeats;
   - `time`, RFC 3339 in UTC;
   - `event`, a fixed name such as `package.refused`;
   - `outcome`;
   - the Agent it concerns, by Supervisor name or `client`;
   - event-specific fields;
   - `prev`, the SHA-256 in hex of the previous entry as written.

   No entry holds a secret in any form. The Client cuts a text field at 256 bytes.
3. **The record is a file of JSON lines.**
   - It lives in `<state dir>/audit/` as `audit.<n>.jsonl`.
   - A file past 10 MiB is closed, and the next entry starts `audit.<n+1>.jsonl`.
   - The first entry of a file carries the hash of the previous file's last entry. The first file
     ever starts from 64 zeros.
   - The Client keeps the last 10 files. It records the removal of the oldest as an entry
     `audit.file_dropped` that names the last hash of the dropped file.
4. **A torn end is repaired on the record.**
   - At start the Client reads the end of the newest file. It takes `seq` from the last whole entry
     and chains on from the last line as it stands.
   - A last line that is not a whole entry is kept and closed with a newline.
   - The next entry records `audit.chain_broken`. It names as `last_whole` the hash of the last
     whole entry before the torn line.
5. **`supervisor audit verify` walks the chain.**
   - It reads the files in order, from the first one kept.
   - It exits 0 when every `prev` and every `seq` holds. A dropped file and a repaired torn end hold
     as clauses 3 and 4 describe them.
   - Otherwise it exits 1 and names the first file and line that break the chain.
6. **A failed write costs the Client nothing.**
   - When an entry cannot be written, the Client logs a warning and takes the decision anyway.
   - Each entry is also a `tracing` event with the target `audit`.

**Out of scope:**

- sending the record to the Server;
- a signed checkpoint, which needs a key the host's administrator cannot read;
- the decisions of a Managed Process.

## Latitude

None.

## Alternatives considered

- **A separate log target without a chain.** Small, and an edited line stays invisible. The human
  chose the chain.
- **Reporting each decision to the Server.** The Server's record would hold it out of the host's
  reach. It needs a protocol extension, which the project does not make, or a second channel.
- **Signed checkpoints, as the Server has.** A key on the host is readable by the host's
  administrator, the one the chain is to hold to account. It adds a key without adding proof.
- **Doing nothing.** After an incident on a host, the order of the Client's decisions rests on a
  log that anyone could have edited.

## Sources / Prior art

- [SEC-append-only-audit-record](SEC-append-only-audit-record.md) and its filesystem chain.
- RFC 6962, Certificate Transparency, for hash chains that make removal visible:
  <https://www.rfc-editor.org/rfc/rfc6962>.
- systemd-journald's Forward Secure Sealing, a local tamper-evident log:
  <https://www.freedesktop.org/software/systemd/man/latest/journalctl.html>.

## Consequences

- Positive: after an incident, `supervisor audit verify` shows whether the Client's record of its
  decisions is whole, and the record shows their order.
- Negative / trade-offs: an administrator who rewrites the whole chain from its first kept file
  leaves no trace, and neither does one who deletes the directory. The record takes up to 100 MiB
  of the state directory.
- Follow-ups: none.

## Enforcement

Tests that carry `Verifies: SEC-client-audit-record-chained`:

-
  [`crates/fleet-agent/src/observability/audit.rs`](../../crates/fleet-agent/src/observability/audit.rs):
  - `each_entry_chains_on_the_one_before` (clauses 2, 3);
  - `a_full_file_hands_the_chain_to_the_next` and `dropping_the_oldest_file_is_on_the_record`
    (clause 3);
  - `a_torn_last_line_is_kept_and_closed_by_a_chain_broken_entry` (clause 4);
  - `verify_names_the_first_line_that_breaks_the_chain` (clause 5);
  - `a_failed_write_is_a_warning` (clause 6).
-
  [`crates/fleet-agent/src/packages/update/installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs):
  `a_rollback_is_on_the_audit_record` (clause 1).
- [`crates/fleet-agent/src/packages/mod.rs`](../../crates/fleet-agent/src/packages/mod.rs):
  `a_refused_signature_is_on_the_audit_record` (clause 1).

Further tests carry the marker:

-
  [`crates/fleet-agent/src/observability/audit.rs`](../../crates/fleet-agent/src/observability/audit.rs):
  `a_name_with_a_leading_zero_or_a_sign_is_no_file_of_the_record` and
  `an_agents_refusals_are_written_through_the_port`.
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  `a_queued_download_below_a_floor_raised_since_is_refused` and
  `every_supervisor_records_its_refusals_on_the_audit_record`.
-
  [`crates/fleet-agent/src/observability/logging.rs`](../../crates/fleet-agent/src/observability/logging.rs):
  `a_raised_level_and_its_fall_back_are_on_the_audit_record`.
- [`crates/fleet-agent/src/reconfigure.rs`](../../crates/fleet-agent/src/reconfigure.rs):
  `a_drift_at_start_is_on_the_audit_record` and `a_refused_configuration_is_on_the_audit_record`.
- [`crates/fleet-agent/src/service/runtime.rs`](../../crates/fleet-agent/src/service/runtime.rs):
  `a_found_panic_is_on_the_audit_record`.
- [`crates/fleet-agent/src/supervisor/agent.rs`](../../crates/fleet-agent/src/supervisor/agent.rs):
  `a_refused_package_offer_is_on_the_audit_record` and
  `a_refused_remote_configuration_is_on_the_audit_record`.
- [`crates/fleet-agent/tests/runtime_wiring.rs`](../../crates/fleet-agent/tests/runtime_wiring.rs):
  `the_client_records_a_refused_offer_on_its_audit_record`.
- [`crates/fleet-core/src/audit_chain.rs`](../../crates/fleet-core/src/audit_chain.rs):
  `a_line_hashes_to_its_sha256_and_the_genesis_is_as_long`.

**Not mechanically decidable:** whether a new security decision of the Client writes an entry
(clause 1). Review decides it.
