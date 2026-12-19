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
- The tests inside `fleet` open a PostgreSQL database at more than sixty places, most of them in
  `ownership` and `session`. They reach private items of `fleet`.
- One parse reads the whole of `server.toml`, the keys of the shared stores included, and refuses
  a key it does not know.

Two texts stand in the way. The specification speaks of one Server that offers both kinds of store
(*Strategy*, G-19). It wins over an ADR, so the human restates it before accepting this one.

And accepted ADRs list the Server's programs, crates, images or stores. A project changes an
accepted ADR only by superseding it
([NUC-decisions-are-proposed-then-accepted §6](NUC-decisions-are-proposed-then-accepted.md)).
Clause 10 narrows or extends single clauses instead, until the next normalization. That departs
from the rule. Who accepts this ADR accepts the departure with it; the alternatives give the
reason.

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
   - It depends on no client of a database or an object store, directly or through another crate.

2. **`fleet-server-ha` holds what only shared stores need.**
   - the PostgreSQL adapters with the schema and its migrations, the source of the database's
     checkpoints among them, and the S3 adapter;
   - the lease, the notifications between instances, and the presence written in batches;
   - the commands `migrate-to-postgres` and `blobs-to-s3`, and `audit-verify` over a database, its
     `--config` form.

3. **The dependency points one way.** `fleet-server-ha` depends on `fleet-server`. No other crate
   depends on `fleet-server-ha`, not as a dev-dependency either.

4. **`server-ha` does everything `server` does.**
   - It takes every store and every combination of stores the Server takes today, a `data_dir`
     alone included.
   - It reads the same `server.toml`, opens the same planes and has the same commands.
   - Both programs start through the same code of `fleet-server`, which is handed the stores. A
     plane or an endpoint is never written twice.

5. **`server` refuses a shared store and names the program that has it.**
   - `fleet-server` keeps the one parse of `server.toml` and its checks, for both programs. The keys
     of the shared stores are values there and name no driver.
   - `server` then refuses, from the file and from the environment:
     - `[database] store = "postgres"` and any `[database.postgres]`;
     - `[blobs] store = "s3"` and any `[blobs.s3]`.
   - This refusal comes before every other check of these sections. So an incomplete section and
     a section beside the wrong store get the same answer.
   - The message names the key and `server-ha`. `server` gives it before it opens a data
     directory, a key or a listener.
   - Some keys are refused beside `store = "fs"` today: `lease_renew_secs`, `lease_secs`,
     `presence_interval_secs`, `pool_size`, `[audit] retain_days`, and a `planes` that names one
     plane. They stay refused. In `server` a message that sends the operator to PostgreSQL or S3
     also names `server-ha`.
   - `server migrate-to-postgres`, `server blobs-to-s3` and `server audit-verify --config` on such
     a configuration fail and name `server-ha`.
   - `server` never falls back to files, as it would then start with an empty revocation list.

6. **What a shared store means for the fleet stays in the core.**
   - `fleet` keeps asking `is_shared()`, and the rules for a shared store stay beside those for
     files.
   - The audit's rules for a chain under a lease stay in `domain::audit`, where
     [SRV-stores-only-behind-ports §3](SRV-stores-only-behind-ports.md) puts them.
   - The port `AgentStore` and the values of `domain::lease` are the interface between the crates.

7. **Both programs are released, at one version.**
   - `server` keeps its name, its image `opamp-fleet-server` and its SBOM.
   - `server-ha` is released for the same targets, in an image of its own,
     `ghcr.io/mbrigl/opamp-fleet-server-ha`. The program is `/usr/local/bin/server-ha` there.
   - One Containerfile builds both images, a target for each. They differ in nothing but the
     program.
   - `server-ha` has an SBOM for each target, `server-ha_<version>_linux_<arch>.cdx.json`.
   - Its image has an attestation of its own, and is tagged only after it verifies.
   - `fleet-server-ha` declares the feature `post-quantum` as `fleet-server` does. Its release
     build passes it, and the SBOM runs name it.

8. **The move changes no behaviour but clause 5.** The REST API, the OpAMP exchange, the audit
   entries, the files under `data_dir`, the schema and the objects in the bucket stay as they are.
   An installation on PostgreSQL or S3 replaces the program and keeps its data and its
   configuration.

9. **No test is lost in the move.**
   - A test against PostgreSQL or S3 moves to `fleet-server-ha` and keeps its assertions, those
     inside `fleet` included.
   - Where such a test reaches a private item, the item becomes public by need
     ([DEV-ten-crates-drivers-apart §20](DEV-ten-crates-drivers-apart.md)).
   - Where that would expose an invariant of `fleet`, a feature that only tests turn on exposes the
     item. No release build has that feature.
   - The scripts and CI jobs that run the suites of a shared store run them in the new crate.

10. **This narrows or extends clauses of accepted ADRs.** Each holds unchanged for everything else.
    The next normalization takes this clause into them.
    - Every accepted clause that speaks of a Server or an instance on PostgreSQL or S3 binds
      `server-ha`, whichever ADR holds it. The clauses below change beyond that.
    - [SRV-state-stores-contract-pair §1](SRV-state-stores-contract-pair.md) and
      [SRV-state-stores-contract-pair §14](SRV-state-stores-contract-pair.md):
      `server-ha` offers every store they name, in production. `server` offers the filesystem alone.
    - [SEC-audit-records-chained §8](SEC-audit-records-chained.md): the
      `--config` form of `server audit-verify` is `server-ha`'s.
    - [SRV-stores-only-behind-ports §1](SRV-stores-only-behind-ports.md): `fleet-server-ha` names
      adapters as the crate root does, its own and those of `fleet-server`.
    - [SRV-stores-only-behind-ports §4](SRV-stores-only-behind-ports.md): the store and the
      checkpoint source of PostgreSQL stay adapters, in `fleet-server-ha`.
    - [SRV-server-grouped-and-ranked §1](SRV-server-grouped-and-ranked.md): `postgres`, `s3` and
      `bridge` leave the group `stores`, and the lease leaves `instance`. The other groups and all
      ranks stand. `fleet-server-ha` stands above them, and no group names it.
    - [DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md) and
      [DEV-ten-crates-drivers-apart §11](DEV-ten-crates-drivers-apart.md):
      `fleet-server-ha` joins the application's crates, with `publish = false`.
    - [SEC-client-secrets-kept-close §1](SEC-client-secrets-kept-close.md):
      `fleet-server-ha` names `zeroize` too. It holds the database's password and the object
      store's secret key.
    - [SEC-post-quantum-hybrid §2](SEC-post-quantum-hybrid.md),
      [SEC-post-quantum-hybrid §3](SEC-post-quantum-hybrid.md),
      [SEC-post-quantum-hybrid §6](SEC-post-quantum-hybrid.md),
      [SEC-post-quantum-hybrid §13](SEC-post-quantum-hybrid.md) and
      [SEC-post-quantum-hybrid §29](SEC-post-quantum-hybrid.md):
      `fleet-server-ha` is one more product and the fourth program with the feature. Every check
      that reads the programs reads it as well. So does the check of the dependency graph without
      the feature.
    - [OPS-releases-glibc-floor-installers §5](OPS-releases-glibc-floor-installers.md),
      [OPS-releases-glibc-floor-installers §7](OPS-releases-glibc-floor-installers.md),
      [OPS-releases-glibc-floor-installers §9](OPS-releases-glibc-floor-installers.md),
      [OPS-releases-glibc-floor-installers §10](OPS-releases-glibc-floor-installers.md),
      [OPS-releases-glibc-floor-installers §13](OPS-releases-glibc-floor-installers.md),
      [OPS-releases-glibc-floor-installers §14](OPS-releases-glibc-floor-installers.md) and
      [OPS-releases-glibc-floor-installers §19](OPS-releases-glibc-floor-installers.md):
      clause 7 adds the second image, its two SBOMs and its attestation. What the ADR says of the
      image holds for both.

**Out of scope:**

- a port for the ownership of Agents that takes `is_shared()` out of `fleet`;
- a standby for a Server on files;
- another database or another object store;
- publishing either crate.

## Latitude

- The modules inside `fleet-server-ha`: no ADR.
- How `fleet-server` takes the stores it is handed, as a type or a trait: no ADR.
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
- **A supersession of each ADR of clause 10.** It is the one way the rule gives for a change
  ([NUC-decisions-are-proposed-then-accepted §6](NUC-decisions-are-proposed-then-accepted.md)).
  Eight successors would restate well over a hundred clauses to change about twenty.
  [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md) met the same choice, and the human chose to
  narrow and to consolidate at a normalization. This draft proposes the same form, and some of its
  items extend a clause rather than narrow it. The form is the human's to accept or refuse.
- **Each crate parses its own part of `server.toml`.** The simple Server would not know the keys
  of the shared stores. It could then refuse them only as unknown keys, without the name of the
  program that takes them.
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
- Negative / trade-offs: an installation on PostgreSQL or S3 must change its program or its image
  at this update. `server` fails with the message of clause 5 until it does.
- Negative / trade-offs: the simple Server still contains the branches for a shared store, which
  it never takes.
- Negative / trade-offs: `fleet-server` still parses the keys of the shared stores, to refuse them
  by name.
- Negative / trade-offs: until a normalization, a reader of the ADRs of clause 10 needs this one
  beside them.
- Negative / trade-offs: more items of `fleet-server` become public, for the second crate and for
  the tests that move with the adapters.
- Negative / trade-offs: a second program is built, scanned and released each time.
- Negative / trade-offs: the `feat/` branches rebase over the move.
- Follow-ups: clause 10 and the moved paths, at the next normalization; a port for ownership, if
  the branches on `is_shared()` hinder a change.

## Enforcement

Tests will carry `Verifies: SRV-ha-server-own-crate`.

In
[`crates/fleet-core/tests/dependency_direction.rs`](../../crates/fleet-core/tests/dependency_direction.rs):

- one resolves the normal dependencies of `fleet-server`, through every crate, and fails when
  `tokio-postgres`, `deadpool-postgres`, `tokio-postgres-rustls` or `object_store` is among them
  (clause 1);
- one fails when a crate names `fleet-server-ha` in any dependency table (clause 3);
- the tests of the crate lists and of the `post-quantum` feature gain the new crate (clauses 7 and
  10).

In the two crates, with the real programs:

- `server` fails on each store, section, key and command that clause 5 refuses, from the file and
  from the environment, and the message names `server-ha`;
- `server-ha` starts on a `data_dir` that `server` wrote, and `server` on it again (clause 4).

The test of the release workflow in `crates/fleet-tools/tests/release_workflow.rs` reads the second
image, its SBOMs and its feature (clause 7).

The suites that run today against PostgreSQL and S3 move with the adapters and keep their
assertions. They decide clause 8 for the shared stores, and the suites of `fleet-server` decide it
for files.

**Not mechanically decidable:** that no endpoint is written twice (clause 4). Nor does a test see a
client of another database or store that enters `fleet-server` (clause 1). Review checks both, and
compares the tests before and after the move (clause 9).
