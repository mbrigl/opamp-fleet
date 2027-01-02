# Ticket: A check that no ADR in force binds crates of more than one repository unless its list names it

## What to build

The check of the *Enforcement* of DEV-records-split-by-repository.
`scripts/check-adr-repositories.sh` reads every ADR in force, proposed ones included as
`scripts/check-adr-backlog-links.sh` reads them, and maps the crates its *Applies to* names to the
five repositories of DEV-libraries-packaged-before-published §2. It fails where an ADR binds crates
of more than one repository and the list beside the check does not name it. The list starts with
every ADR that clause 3 restates, those bound to every workspace by their *Decision* among them,
and shrinks as the successor of `opamp-fleet` supersedes each. `nuc gate` runs the check and its
self-test.

An *Applies to* names a crate in three forms: a path under `crates/<name>/`, a file in it
included; the bare name with a hyphen, such as `hivevm-pki`; and the bare name with an underscore,
such as `hivevm_nofollow`. A `crates/<name>` that is no directory, such as the deleted
`crates/fleet-core/`, and a bare `crates/` name no crate.

## Acceptance criteria

- [ ] Given an ADR in force whose *Applies to* names `crates/fleet-agent/` and
  `crates/fleet-protocol/`, when the list does not name it, then the check fails and names the
  ADR.
- [ ] Given the same ADR, when the list names it, then the check passes.
- [ ] Given an ADR in force whose *Applies to* names `crates/fleet-agent/src/main.rs` and
  `hivevm_nofollow`, or `crates/fleet-agent/` and `hivevm-pki`, when the list does not name it,
  then the check fails.
- [ ] Given an ADR in force whose *Applies to* names only `crates/fleet-server/` and
  `crates/fleet-server-ha/`, when the list does not name it, then the check passes; given one that
  names `crates/fleet-server/` and `crates/fleet-protocol/`, then it fails.
- [ ] Given an ADR in force whose *Applies to* names `crates/fleet-agent/`, `crates/fleet-core/`,
  which is no directory, and `crates/`, when the list does not name it, then the check passes.
- [ ] Given a superseded ADR that names `crates/fleet-agent/` and `crates/fleet-protocol/`, when
  the list does not name it, then the check passes.
- [ ] Given a `NUC-` ADR, DEV-libraries-packaged-before-published, or
  DEV-records-split-by-repository that names crates of several repositories, when the list does
  not name it, then the check passes.
- [ ] Given a name on the list that is no ADR in force, such as a superseded or a missing one, when
  the check runs, then it fails and names the entry.
- [ ] Given a directory under `crates/` that no repository holds, when the check runs, then it
  fails and names the directory.
- [ ] Given the record on `main`, when the check runs with the list as first written, then it
  passes. The list names, besides the ADRs that name crates of several repositories,
  DEV-tests-nextest-sensor-chromium, DEV-ports-and-adapters, OPS-releases-glibc-floor-installers,
  DEV-design-revisions-mostly-light, DEV-local-gate-scopes-affected-crates,
  DEV-maintainer-decides-agents-implement, OPS-actions-pinned-to-commit-sha and
  OPS-product-checks-in-ci-workflow. Whether more belong on it is the maintainer's to read.
- [ ] The self-test cites DEV-records-split-by-repository with a `Verifies:` marker, and both have
  a `[[check]]` table in `nuc.toml`.

## Read first

- Touches: `scripts/check-adr-repositories.sh`, `scripts/test-check-adr-repositories.sh`,
  `nuc.toml`, and the list, whose path goes to `nuc sense binding-adrs` once it is chosen.
- DEV-records-split-by-repository §3, §4 and §8, and its *Enforcement*; the count of its *Context*
  (37 or more ADRs to restate, the workspace-wide ones named there).
- DEV-libraries-packaged-before-published §2, the crates of each repository. It lists a
  `fleet-server` under `opamp-fleet` too; today's `crates/fleet-server` is not that one, and
  stands for `opamp-fleet-server-ha` until step 5.
- The golden path: `scripts/check-adr-backlog-links.sh` and its self-test, which read the record
  already; the self-tests under `scripts/test-check-*.sh` build a fixture record in a temporary
  directory.
- Open: the name and the format of the list are the ticket's to choose.

## Blocked by

- None (can start immediately)

## Mode

with the human: DEV-maintainer-decides-agents-implement lets nothing run unattended, and which
ADRs bind every workspace by their *Decision* is a judgement the maintainer reads on the list.
