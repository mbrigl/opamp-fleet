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
- a retried offer can earn a second retry, because the retry file and the probation end apart.
  Ticket 14 fixes it first, with the retry recorded in the marker.

The session proposes, with the human, how the self-update records its progress: one record
written atomically, or the present files with one order of writes that a test pins. The answer
supersedes the self-update records whose clauses name the files. Then it implements it.

The human decided on 2026-11-30: one record, written atomically through a temporary file and a
rename. 0.8.9 is not released, so the files new in it need no migration. A start reads the
`update-marker.json` of 0.8.8 once. The change lands before the release of 0.8.9 if it can.

## Acceptance criteria

- [ ] Given the human's choice, an ADR is proposed and accepted before any code changes.
- [ ] Given a crash between any two writes of a self-update, when the next run starts, then it
  reports one outcome, keeps or ends the retry as the accepted ADR says, and keeps the cause of a
  rollback. A test with a fake filesystem or a killed child decides it.
- [ ] Given the change, `SelfUpdater` and `installer::install` are no wider than before.

## Read first

- Touches: `crates/fleet-agent/src/update/mod.rs`, `crates/fleet-agent/src/update/installer.rs`,
  `crates/fleet-agent/src/engine.rs`, `crates/fleet-agent/src/service/runtime.rs`
- The proposed records
  [CLT-self-update-state-one-record](../../adr/CLT-self-update-state-one-record.md),
  [CLT-self-update-commits-via-record](../../adr/CLT-self-update-commits-via-record.md),
  [CLT-self-update-echo-in-record](../../adr/CLT-self-update-echo-in-record.md) and
  [CLT-self-update-retry-in-record](../../adr/CLT-self-update-retry-in-record.md), read in full.
  Their acceptance supersedes CLT-self-update-commits-with-supervisors,
  CLT-self-update-echo-outlasts-restarts and CLT-self-update-marker-marks-retry.
- The records CLT-self-update-deadline-names-cause and CLT-self-update-waits-for-probation, and
  their proposed successors CLT-self-update-deadline-server-fallback and
  CLT-self-update-probation-reports-installing, which name the marker's fields.
- Ticket `docs/plan/revision-2026-11-30/12-normalization-notes-from-client-bounds.md`, which
  proposes to merge these records.

## Blocked by

- docs/plan/revision-2026-11-30/14-a-retried-self-update-is-retried-once.md

## Mode

with the human: the direction is decided, and the successors of the self-update records that
name the files wait for the human's acceptance before any code.
