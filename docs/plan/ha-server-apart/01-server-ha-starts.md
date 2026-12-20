# Ticket: `server-ha` starts through the Server's own code

## What to build

The tracer bullet. The start of the Server becomes code of the `fleet-server` library that is
handed the stores it may open. The new crate `fleet-server-ha` builds the program `server-ha`,
which calls it. The adapters stay where they are for now, so `server` still does what it does today
and `server-ha` does the same.

## Acceptance criteria

- [ ] Given a `data_dir` that `server` wrote, when `server-ha` starts on it and stops, and `server`
      starts on it again, then each serves both planes with the records the other left.
- [ ] Given a configuration on PostgreSQL, when `server-ha` starts on it, then it takes a lease and
      serves as `server` does.
- [ ] Given each command of `server`, when `server-ha` runs it with the same arguments, then the
      output, the files it writes and the exit code agree, the usage line's program name aside.
- [ ] Given the sources of both programs, when they are read, then each holds only its entry and
      what it hands over, and no plane, endpoint or command is written twice.
- [ ] Given the workspace, when a crate names `fleet-server-ha` in any dependency table, then the
      structural test fails. A case of the test shows that it fails.
- [ ] Given the manifest of `fleet-server-ha`, when the structural test reads it, then it has
      `publish = false` and a `post-quantum` feature that only forwards, as the other programs
      have.
- [ ] Given the suites of `fleet-server`, when they run, then each passes with no expectation
      changed.

## Read first

- Touches: `crates/fleet-server/src/main.rs`, `crates/fleet-server/src/lib.rs`,
  `crates/fleet-server/src/instance.rs`, `crates/fleet-server-ha/`, `Cargo.toml`,
  `crates/fleet-core/tests/dependency_direction.rs`, `scripts/check-rust.sh`,
  `docs/ARCHITECTURE.md`.
- SRV-ha-server-own-crate, clauses 2, 3, 4, 7 and 10 and its *Enforcement*;
  SRV-stores-only-behind-ports §1; SRV-one-server-per-data-dir §1: the lock is
  held until the process ends.
- The golden path for starting both programs in a test:
  `crates/fleet-server/tests/data_dir_lock.rs`.
- The seam: the structural test, and a new test of the real programs in `crates/fleet-server-ha/`,
  which builds `server` through Cargo, since a crate sees only its own binaries.

## Blocked by

- None (can start immediately)

## Mode

with the human: it sets the form every later ticket builds on.
