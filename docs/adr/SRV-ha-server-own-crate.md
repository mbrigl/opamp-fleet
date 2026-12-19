# SRV-ha-server-own-crate: The Server on files is one program, and the Server on shared stores another, built from a crate of its own

- **Status:** 🟡 proposed
- **Date:** 2026-12-19
- **Deciders:** Markus Brigl
- **Applies to:** `crates/fleet-server/` with its manifest, its `stores` group, `instance.rs`, `config.rs`, `lib.rs` and `main.rs`, the new crate `crates/fleet-server-ha/`, `Cargo.toml`, `crates/fleet-core/tests/dependency_direction.rs`, the release workflow and `packaging/container/`, the scripts under `scripts/` that name the Server's crate, `config/server.toml`, `docs/ARCHITECTURE.md`, and every document that tells an operator which Server to install

## Context

The Server keeps its state under a data directory, or in PostgreSQL and an S3-compatible object
store (G-19). On the shared stores several instances serve one fleet and take over from each
other (G-20). Today one program, `server`, does both, and `server.toml` chooses.

The human wants the project to offer a simple Server, with high availability kept apart from it.
What one program costs:

- Every Server carries the PostgreSQL and the S3 client with their dependencies, though a Server
  on files never calls them. Each is code an advisory can hit.
- Whoever reads the Server to change it reads leases, notifications and a schema on the way. The
  files under `stores/postgres/` are among the largest of the crate.
- `server.toml` explains stores, leases and pools that most installations do not have.

What is already in place:

- Every storage port is the core's, and only the crate root names an adapter
  ([SRV-stores-only-behind-ports](SRV-stores-only-behind-ports.md)). So the adapters can leave the
  crate without a change to a plane.
- The lease reaches the planes as values of `domain::lease`, and a Server without one passes none.
- A further crate needs a concrete need a module cannot meet, a dependency boundary among them
  ([DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md)). Two programs, one without
  the database drivers, are that need.

What is not:

- `fleet` asks its Agent store `is_shared()` at more than twenty places and behaves differently on
  a shared store: the take of an Agent, what is read again, what a rollout reads.
- `instance.rs` holds the lease and the notifications, and also what every Server uses: serving
  its planes, and retrying a restart.
- Tests inside `fleet` and `trust` run against PostgreSQL, most of them in `ownership` and
  `session`.

The human chose on 2026-12-19:

- high availability stays in this project, in a crate of its own;
- the simple Server keeps its state on files alone;
- two programs are released;
- the adapters and the lease move, and the branches on `is_shared()` stay in the core;
- records on files with artifacts in S3 stay possible, in the program with the shared stores.

## Decision

We will build the Server as two programs: `server`, which keeps its state on files, and
`server-ha`, from the crate `fleet-server-ha`, which adds PostgreSQL, S3 and several instances.

1. **`server` keeps its state under `data_dir` and nowhere else.**
   - Its crate `fleet-server` holds the core, the planes, the filesystem stores, the audit writer,
     its export and its checkpoints.
   - It depends on no client of a database or an object store.

2. **`fleet-server-ha` holds what only shared stores need.**
   - the PostgreSQL adapters with the schema and its migrations, and the S3 adapter;
   - the lease, the notifications between instances, and the presence written in batches;
   - the sections of `server.toml` that configure them;
   - the commands `migrate-to-postgres` and `blobs-to-s3`, and `audit-verify` over a database.

3. **The dependency points one way.** `fleet-server-ha` depends on `fleet-server`. No other crate
   depends on `fleet-server-ha`, not as a dev-dependency either.

4. **`server-ha` does everything `server` does.**
   - It takes every store and every combination of stores the Server takes today, a `data_dir`
     alone included.
   - It reads the same `server.toml`, opens the same planes and has the same commands.
   - Both programs start through the same code of `fleet-server`, which is handed the stores. A
     plane or an endpoint is never written twice.

5. **`server` refuses a shared store and names the program that has it.**
   - `[database] store = "postgres"` and `[blobs] store = "s3"` fail its startup. So do the keys
     that configure them, in the file and in the environment.
   - The message names the key and `server-ha`.
   - The commands of clause 2 fail the same way.
   - It never falls back to files, as it would then start with an empty revocation list.

6. **What a shared store means for the fleet stays in the core.**
   - `fleet` keeps asking `is_shared()`, and the rules for a shared store stay beside those for
     files.
   - The audit's rules for a chain under a lease stay in `domain::audit`, where
     [SRV-stores-only-behind-ports §3](SRV-stores-only-behind-ports.md) puts them.
   - The port `AgentStore` and the values of `domain::lease` are the interface between the crates.

7. **Both programs are released, at one version.**
   - `server` keeps its name and its image `opamp-fleet-server`.
   - `server-ha` is released as `server` is: in an image of its own, `opamp-fleet-server-ha`, with
     its SBOM.
   - Both are built and checked alike, the `post-quantum` build among the checks.

8. **The move changes no behaviour but clause 5.** The REST API, the OpAMP exchange, the audit
   entries, the files under `data_dir`, the schema and the objects in the bucket stay as they are.
   An installation on PostgreSQL or S3 replaces the program and keeps its data and its
   configuration.

9. **The ADRs on shared stores bind `server-ha`.**
   - [SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md) and
     [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md) hold for it in full, as
     they held for the one program.
   - Where either offers the operator a choice of store, `server-ha` is the program that offers
     it. `server` offers the filesystem.
   - The groups and ranks of [SRV-server-grouped-and-ranked](SRV-server-grouped-and-ranked.md)
     stand in `fleet-server`. `fleet-server-ha` stands above all of them, as the crate root does,
     and no group names it.

**Out of scope:**

- a port for the ownership of Agents that takes `is_shared()` out of `fleet`;
- a standby for a Server on files;
- another database or another object store;
- publishing either crate.

## Latitude

- The modules inside `fleet-server-ha`: no ADR.
- How `fleet-server` takes the stores it is handed, as a type or a trait: no ADR.
- How tests of both crates share fixtures, such as behind a feature only tests turn on: no ADR.
- Whether the move lands in one change or several: no ADR, as long as each passes the checks.

## Alternatives considered

- **Leave high availability to the infrastructure.** One Server on files, restarted elsewhere by
  an orchestrator, would drop the leases, the notifications and the schema from the project. It
  would also drop G-20, which asks that the fleet is served on when an instance is lost. The human
  kept it.
- **A Cargo feature.** One crate, compiled with or without the shared stores. Every check would
  run over both builds, and a missing `cfg` would show only in one of them. The compiler holds a
  crate's boundary in every build.
- **A group inside `fleet-server`.** The smallest change, and the structural test could hold it.
  But the program would still carry the drivers, and the simple Server would be simple on paper
  only.
- **The simple Server with PostgreSQL, without instances.** The choice of a store and the number
  of instances are different questions. But the database brings the drivers, the schema and its
  migrations back, the larger part of what moves. Who wants one instance on PostgreSQL runs one
  `server-ha`.
- **One program with both.** It spares the operator a choice and an update its exchange of the
  program. It leaves every installation with the code this decision takes out.
- **Ownership behind a port, at once.** The core would know no shared store at all. It rebuilds
  `ownership`, `session`, `rollout`, `placement` and `views`, the code where a mistake loses an
  Agent. The human chose the smaller cut. This decision leaves the larger one open.
- **`server-ha` only with PostgreSQL and S3 together.** Fewer combinations to test. But an
  installation with records on files and artifacts in S3 would have to migrate for no gain.

## Sources / Prior art

- The answers of the human of 2026-12-19, listed in the Context.
- The catalogue entry
  [ports and adapters](../../.agents/skills/propose-adr/concepts/ports-and-adapters.md) of the
  `propose-adr` skill.
- *The Twelve-Factor App*, IV. Backing services, <https://12factor.net/backing-services>: a
  backing service is exchanged by configuration, without a change of code. This decision departs
  from it for the simple Server on purpose, and keeps it for `server-ha`.
- [DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md),
  [SRV-server-grouped-and-ranked](SRV-server-grouped-and-ranked.md),
  [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md),
  [SRV-stores-only-behind-ports](SRV-stores-only-behind-ports.md) and
  [SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md), as they stand.
- The code at `main` 553482290: the calls of `is_shared()`, the modules that name
  `stores::postgres`, `stores::s3` or `instance`, and the manifest of `fleet-server`.

## Consequences

- Positive: the simple Server carries no database and no object store client. An advisory against
  one concerns `server-ha` alone.
- Positive: the compiler keeps the planes and the core from PostgreSQL and S3.
- Positive: an operator of one Server reads a configuration without leases and pools.
- Negative / trade-offs: an installation on PostgreSQL or S3 must change its program or its image
  at this update. `server` fails with the message of clause 5 until it does.
- Negative / trade-offs: the simple Server still contains the branches for a shared store, which
  it never takes.
- Negative / trade-offs: more items of `fleet-server` become public, for the second crate and for
  the tests that move with the adapters.
- Negative / trade-offs: a second program is built, scanned and released each time.
- Negative / trade-offs: the `feat/` branches rebase over the move.
- Follow-ups: the specification's strategy and G-19, which speak of one Server that offers both;
  the ADRs' paths, at the next normalization; a port for ownership, if the branches on
  `is_shared()` hinder a change.

## Enforcement

Tests will carry `Verifies: SRV-ha-server-own-crate`.

In
[`crates/fleet-core/tests/dependency_direction.rs`](../../crates/fleet-core/tests/dependency_direction.rs):

- one reads the manifests and fails when `fleet-server` names `tokio-postgres`,
  `deadpool-postgres`, `tokio-postgres-rustls` or `object_store`, or when any crate names
  `fleet-server-ha` (clauses 1 and 3).

In the two crates, with the real programs:

- `server` fails on each key and each command of clause 5, and the message names `server-ha`;
- `server-ha` starts on a `data_dir` that `server` wrote, and `server` on it again (clause 4).

The suites that run today against PostgreSQL and S3 move with the adapters and keep their
assertions. They decide clause 8 for the shared stores, and the suites of `fleet-server` decide it
for files.

**Not mechanically decidable:** that no endpoint is written twice (clause 4). Nor can a test see
that the release offers both programs alike (clause 7), beyond what the tests of the release
workflow read. Review checks both.
