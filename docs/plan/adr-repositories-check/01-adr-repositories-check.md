# Ticket: A check that no ADR in force binds crates of two repositories unless its list names it

## What to build

The check of the *Enforcement* of DEV-records-split-by-repository.
`scripts/check-adr-repositories.sh` reads every ADR in force and maps the crates its *Applies to*
names to the five repositories of DEV-libraries-packaged-before-published §2. It fails where an ADR
binds crates of more than one repository and the list beside the check does not name it. The list
starts with every ADR that clause 3 restates, those bound to every workspace by their *Decision*
among them, and shrinks as the successor of `opamp-fleet` supersedes each. `nuc gate` runs the check
and its self-test.

## Acceptance criteria

- [ ] Given an ADR in force whose *Applies to* names `crates/fleet-agent/` and
  `crates/fleet-server/`, when the list does not name it, then the check fails and names the ADR.
- [ ] Given the same ADR, when the list names it, then the check passes.
- [ ] Given a `NUC-` ADR, DEV-libraries-packaged-before-published, or
  DEV-records-split-by-repository that names crates of several repositories, when the list does
  not name it, then the check passes.
- [ ] Given a name on the list that is no ADR in force, such as a superseded or a missing one, when
  the check runs, then it fails and names the entry.
- [ ] Given a directory under `crates/` that no repository holds, when the check runs, then it
  fails and names the directory.
- [ ] Given today's `crates/fleet-agent`, `crates/fleet-server` and `crates/fleet-server-ha`, when
  the check maps them, then the first stands for `opamp-fleet-client` and the other two for
  `opamp-fleet-server-ha`.
- [ ] Given the record on `main`, when the check runs with the list as first written, then it
  passes, and the list names the ADRs of clause 3 that bind every workspace by their *Decision*
  as well, each by hand.
- [ ] The self-test cites DEV-records-split-by-repository with a `Verifies:` marker, and both have
  a `[[check]]` table in `nuc.toml`.

## Read first

- Touches: `scripts/check-adr-repositories.sh`, `scripts/test-check-adr-repositories.sh`, the list
  beside them, `nuc.toml`
- DEV-records-split-by-repository, clauses 3, 4 and 8, *Enforcement*; the count of its *Context*
  (37 or more ADRs to restate, the workspace-wide ones named there).
- DEV-libraries-packaged-before-published §2, the crate of each repository.
- The golden path: `scripts/check-adr-backlog-links.sh` and its self-test, which read the record
  already; the self-tests under `scripts/test-check-*.sh` build a fixture record in a temporary
  directory.
- Open: the name and the format of the list are the ticket's to choose.

## Blocked by

- None (can start immediately)

## Mode

with the human: DEV-maintainer-decides-agents-implement lets nothing run unattended, and which
ADRs bind every workspace by their *Decision* is a judgement the maintainer reads on the list.
