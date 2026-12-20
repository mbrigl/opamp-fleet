# Spec: OpAMP 0.21 — a restart reports its outcome, and a Package can be uninstalled

## Problem

An operator who restarts an Agent's Managed Process learns only that the restart was queued. Did
it reach the host, did the process come back, or did it fail to start? The answer is guesswork from
the health that follows.

An operator who no longer wants a piece of software on the hosts of a Deployment cannot remove
it. Taking the Package out of the Deployment stops new offers, but every host keeps the program it
has and goes on running it.

The protocol the fleet speaks is pinned to `opamp-spec` v0.20.0. Upstream released v0.21.0 on
2026-12-10, with command status reporting and two package statuses for an uninstall. The check of
the Baseline warns on every run.

## Solution

The fleet speaks `opamp-spec` v0.21.0, and is tested against `opamp-go` v0.26.0, which implements
it.

A restart the operator asks for carries an identifier. The Agent reports it executing, then
completed once the Managed Process runs again, or failed, or unsupported. The operator sees the
last command of each Agent and its outcome in the REST API and the UI, and the outcome stands in
the audit record.

An operator can uninstall a Package from a Deployment by an act of its own. Once rolled out, each
Agent the Deployment claims stops its Managed Process and deletes its program and its data. It
reports `Uninstalling`, then the package is gone, or `UninstallFailed` with the reason. The Client
never uninstalls itself.

## Existing behaviour

- A restart is queued through the REST API, delivered as a command-only message, pushed over
  WebSocket or taken on the next poll over HTTP, and answered `202`. Nothing reports back. The
  restart tests of both transports, of the REST API, of the audit export, and of the Client's
  Supervisor and its process adapter pin this. They stay green; a Server that sets no command
  identifier and a Client that reports no status must still work together, as the Baseline asks.
- Removing a Package from a Deployment keeps it on the hosts, and a press pins what each Agent is
  offered into its assignment. Both stay: only the new act uninstalls, through what a press pins.
  An Agent is never sent an empty package set today; an empty offer only echoes its hash on the
  Client. The Deployment, rollout and package tests pin this.
- The Client refuses an offer that lacks its own package but holds another, and the self-Agent
  never declares that it accepts a restart. Both stay.
- A Supervisor removed from the Supervisor set is retired and its directory purged. That path is
  untouched; an uninstall keeps the Supervisor, without its program.
- Stored Agents, assignments and Deployments gain fields. A record written before reads with them
  empty, in the file store by its own rule for earlier records, and in PostgreSQL by a migration.

## Goals served

- G-12 — the conformance matrix records the new Baseline, row by row.
- G-13 — the Baseline follows upstream's release.
- G-2 — the Server knows whether a restart landed, and what is installed.
- G-10 — the Server manages an agent's software through its whole life, removal included.

## User stories

1. As an operator, I want a restart to tell me when the process runs again, so that I do not
   read it from the health that follows.
2. As an operator, I want a failed or unsupported restart shown with its reason, so that I can
   act on it.
3. As an operator, I want the restart call to answer with the command's identifier, so that a
   script can follow that one command.
4. As an auditor, I want each restart's outcome in the audit record, beside who asked for it.
5. As an operator, I want to uninstall a Package from the hosts of a Deployment by an explicit
   act, so that an edit of the Deployment never removes software by mistake.
6. As an operator, I want to see each Agent uninstalling, and an uninstall that failed with its
   reason, so that I know which hosts still hold the program.
7. As an operator, I want a later offer of a Package to install it again from scratch, so that
   an uninstall is not a dead end.
8. As an operator of a fleet with other OpAMP agents, I want the Server to show their
   `Uninstalling` and `UninstallFailed`, so that the fleet view does not hide them.
9. As a maintainer, I want the Baseline check quiet again, and the interop job on an `opamp-go`
   that speaks the Baseline.

## Implementation decisions

- The Baseline moves by the procedure of the conformance document, step by step: the vendored
  schema of v0.21.0 replaces that of v0.20.0, the protocol crate's version becomes 0.21.0, and the
  matrix gains every new bit with its maturity and status. Message attestation is recorded as not
  planned in this move; it waits for a decision of its own.
- The interop oracle moves to `opamp-go` v0.26.0. The Collector oracle stays on its pin: it tests
  the Supervisor Endpoint, which v0.21.0 does not touch.
- The Server gives each command an identifier, a fresh UUID, and never resends a command whose
  status did not arrive. It keeps the last command of each Agent, with its type, identifier,
  status, error, and times, in the Agent's record in both stores.
- The restart route answers `202` with the identifier. The Agent's view in the REST API and in
  the UI shows its last command: queued, sent once a connection took it, then the status the
  Agent reports. A terminal status writes one audit entry. Every Server instance sees the same
  last command.
- The Client declares that it reports command status on each Supervisor-backed Agent. It reports
  executing when it hands the restart to the process adapter, completed once the process runs
  again, and failed where the process adapter reports that the start failed. A repeat of the
  identifier it handled last reports that command's status again, without a second restart. The
  self-Agent declares neither restart nor command status, and ignores a restart, as today.
- How a Package is uninstalled is the proposed ADR PKG-uninstall-on-explicit-removal: the act and
  its mark, what a press pins, the offer and its hash, what a host deletes and keeps, the
  self-Agent, what the Agent reports, and the audit record.
- The Server shows `Uninstalling` and `UninstallFailed` from any Agent from the Baseline move on;
  their audit entry comes with the act.
- The tickets: 01 moves the Baseline; 02 and 03 are the Server's and the Client's half of command
  status; 04 and 05 those of the uninstall. 05 follows 03, since both change the Client's
  Supervisor and process adapter.

## Testing decisions

- The Baseline move: the build test that holds the crate's version to the Baseline, and the interop
  scenarios against `opamp-go` v0.26.0, with a scenario for command status in both directions.
- Command status: the transport tests of the Server for restart, extended by the identifier and the
  report; the Client's Supervisor and process adapter tests, extended by the statuses; the REST
  API tests of the restart route and the Agent view; the audit export test.
- Uninstall: the Deployment and package tests of the Server for the act and the offer; the Client's
  Supervisor process tests for the stop, the deletion, the statuses, and a failed deletion; the
  file and PostgreSQL store tests for the new fields.

## Out of scope

- Message attestation (signed `ServerToAgent`, the trust chain, Trust On First Use). It gets its
  own ADR later.
- Resending a command whose status did not arrive.
- Any command other than restart; the Baseline defines no other.
- Moving the Collector oracle.
- Uninstalling the Client itself, which stays `service uninstall` on the host.
- Removing a Supervisor from the Supervisor set, which stays as it is.

## ADR impact

- API-protocol-checked-by-two-oracles binds the Baseline and the oracles. Its clause 1 names the
  Baseline `v0.20.0` in its text; the next normalization moves that word, since an accepted ADR
  changes only there.
- PKG-signed-packages-and-delivery and SRV-deployments-and-pinned-rollouts bind the offer and the
  Deployment. The new ADR extends them.
- SRV-deployments-and-pinned-rollouts: an Agent claimed later waits for a press, and taking
  content away never uninstalls. The new ADR keeps the first, and narrows the second for its own
  act; the next normalization moves that clause's text.
- CLT-plugins-act-through-the-core §9 and CLT-accounts-network-and-sysusers bind the purge of a
  retired Supervisor. The new ADR moves what it deletes into a tombstone, which the same purge
  deletes unchanged, and sends the Plugin no `Uninstall`, since the Supervisor stays.
- PKG-versions-high-water-mark-floor holds a reinstall to the type's high-water mark and floor.
- CLT-supervisor-set-and-log-level binds the Supervisor and its kinds.
- SEC-audit-records-chained binds the new audit entries.
- New, proposed in this plan: PKG-uninstall-on-explicit-removal. Tickets 04 and 05 wait for it to
  be accepted.
- Command status needs no ADR of its own: it is the Baseline's behaviour, recorded in the
  conformance matrix, and the choices beyond it (an identifier per command, no resend, one audit
  entry) are reversible and named here.
