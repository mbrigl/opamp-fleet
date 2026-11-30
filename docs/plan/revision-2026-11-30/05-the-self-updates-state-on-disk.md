# Ticket: The self-update keeps its state on disk in fewer records

## What to build

The self-update's state grew over `client-bounds` into four files and a port of ten methods:

- `update-marker.json`, whose `UpdateMarker` gained `switched_at`, `supervisors`, `replied`,
  `unhealthy` and `rolling_back` in five tickets;
- `update-outcome.json`, `update-retry.json` and `update-echo.json`, each written and removed on
  its own;
- the port `SelfUpdater` in `update/mod.rs`, which gained `named_supervisors`, `spend_retry`,
  `end_retry`, `record_probation`, `record_echo` and `end_echo`;
- `installer::install`, which takes eight arguments under `allow(clippy::too_many_arguments)`.

The concept, one self-update's progress, is spread over files whose order of writes decides what
a crash leaves. The evidence:

- the self-update review found two crash windows between the files (findings 4 and 5) and a
  marker that a second offer overwrote (finding 2);
- the fixes' review found a leftover outcome that can take a new version off probation (note 6)
  and a rollback whose audit entry is written twice (note 5);
- the backlog entry `docs/backlog/a-retried-self-update-can-be-retried-twice.md` arises because
  the retry file and the probation end apart. One of its two directions is this ticket.

The session proposes, with the human, how the self-update records its progress: one record
written atomically, or the present files with one order of writes that a test pins. The answer
supersedes the self-update records whose clauses name the files. Then it implements it.

## Acceptance criteria

- [ ] Given the human's choice, an ADR is proposed and accepted before any code changes.
- [ ] Given a crash between any two writes of a self-update, when the next run starts, then it
  reports one outcome, keeps or ends the retry as the accepted ADR says, and keeps the cause of a
  rollback. A test with a fake filesystem or a killed child decides it.
- [ ] Given the change, `SelfUpdater` and `installer::install` are no wider than before.

## Read first

- Touches: `crates/fleet-agent/src/update/mod.rs`, `crates/fleet-agent/src/update/installer.rs`,
  `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/src/service/runtime.rs`
- The records CLT-self-update-commits-with-supervisors, CLT-self-update-deadline-names-cause,
  CLT-self-update-retries-once, CLT-self-update-echo-outlasts-restarts and
  CLT-self-update-waits-for-probation, read in full.
- Ticket `docs/plan/revision-2026-11-30/12-normalization-notes-from-client-bounds.md`, which
  proposes to merge these records.

## Blocked by

- None (can start immediately)

## Mode

with the human: it changes what a crash leaves and supersedes accepted records. The human also
decides the backlog entry's direction.
