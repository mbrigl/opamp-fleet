# SRV-stores-only-behind-ports: The Server reaches its storage, the audit record's included, only through the core's ports

- **Status:** 🟡 proposed
- **Date:** 2026-12-19
- **Deciders:** Markus Brigl
- **Applies to:** every module of `crates/fleet-server/src/` outside `#[cfg(test)]` that names `stores`, the ports `AuditStore` and `CheckpointSource`, the audit record's port and rules in `crates/fleet-server/src/domain/audit.rs` and its submodules, `crates/fleet-server/src/stores/audit_log.rs`, `crates/fleet-server/src/stores/checkpoint.rs`, the core crates and prefixes, the group test and the roles in `crates/fleet-core/tests/dependency_direction.rs`, and `docs/ARCHITECTURE.md`

## Context

The Server keeps its records under its data directory or in PostgreSQL, and its artifacts there
or in an S3-compatible object store, as the operator names (G-19). Several instances share one
database and one bucket (G-20). Which backend serves is a choice of the configuration. The code
that serves the fleet must work the same over each, and a new backend must not touch it.

[SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md) gives every domain one
storage port. [DEV-ports-and-adapters](DEV-ports-and-adapters.md) puts the ports in the core and
the adapters at the edge. [SRV-server-grouped-and-ranked](SRV-server-grouped-and-ranked.md) ranks
the Server's groups from the bottom: `domain` 1, `trust` 2, `fleet` 3, `stores` 4, `listeners`
5, `agent_plane` and `operator_plane` 6, the crate root above them. A group may name only the
groups ranked below it.

The code at `main` c8419fbf4 shows two gaps.

**The ranks keep the planes from no adapter.** `domain`, `trust` and `fleet` rank below `stores`
and cannot name it. `listeners` and both planes rank above it and may name every adapter in it:
`stores::fs`, `stores::postgres`, `stores::s3`, the audit writer and the export. None of them
does today. Outside `#[cfg(test)]` the only modules that name `stores` are the crate root's
(`lib`, `main`, `instance`, `config`, `migrate`) and `stores`' own. Nothing holds that. A use
case that calls `stores::postgres::PgAgentStore` directly passes every test, and the plane then
works over one backend only.

**The audit record's core sits in an adapter.** The port every security decision is recorded
through, `Audit`, lives in `domain::audit`, and the planes name only that. Everything behind it
lives in `stores`, whose role is adapter:

- the record's storage port, `AuditStore`, in `stores::audit_log`, with the values it speaks in
  (`Tail`, `Chain`);
- the port that answers the newest checkpoint and the heads, `CheckpointSource`, in
  `stores::checkpoint`;
- the rules [SEC-audit-records-chained](SEC-audit-records-chained.md) decides: how an entry is
  written as its line (`render`) and hashed (`line_hash`), what `verify` finds a chain to hold,
  how refusals are counted per event and peer past ten a second, the share of the channel they
  may take, which chain a line goes into under a lease and how a decision taken under a lapsed
  lease or none is marked, and when the file store rotates;
- the writer thread, its channel, the signing thread, and the adapters of the filesystem, of
  PostgreSQL and of the export.

These are the only two public traits `stores` declares. Every other storage port is the core's.
The audit record is so the one store whose rules are tested through an adapter module, and whose
port a new backend finds among the adapters.

The catalogue entry
[ports and adapters](../../.agents/skills/propose-adr/concepts/ports-and-adapters.md)
gives the rule a test decides: no module of the core imports an adapter or a technology. It
leaves to review a port no wider than its callers need and a core free of an adapter's
vocabulary. [DEV-ports-and-adapters](DEV-ports-and-adapters.md) leaves open what counts as a
technology: the code and its structural test show it.

`render` builds its line with `serde_json` and formats its instant with `time`. Neither reads a
file, a socket, a process or a clock: one encodes a value, the other formats an instant it is
handed. The core's crate list in the structural test names neither today.

The human chose, on 2026-12-19:

- the ports and the rules of the audit record move into the core, and the threads stay adapters;
- one ADR, since both gaps are the same rule;
- every group but `stores` itself names no adapter, so that only the crate root chooses one.

## Decision

We will reach the Server's storage, the audit record's included, only through ports the core
owns, and let only the crate root name the adapters behind them.

1. **Only the crate root and `stores` name `stores`.**
   - No module of `domain`, `trust`, `fleet`, `listeners`, `agent_plane` or `operator_plane`
     names `stores` or anything below it. This holds by path, through a `use` and through a
     re-export.
   - The crate root (`lib`, `main`, `instance`, `config`, `migrate`, `clock`) chooses the adapters
     and hands them to the core as ports.
   - The ranks of [SRV-server-grouped-and-ranked](SRV-server-grouped-and-ranked.md) stand. This
     clause adds to its clause 3 and changes no rank.
   - A test of any group may name what it needs.

2. **Every storage port is the core's.**
   - `stores` declares no `pub` trait.
   - `AuditStore` and `CheckpointSource` move to `domain::audit`, with the values they speak in.
   - Their methods stay as they are. Their shape is not this decision.

3. **The audit record's rules are the core's.** `domain::audit` holds, with the role core:
   - the line an entry is written as, and its hash;
   - `verify` over a chain's lines, and what it finds;
   - the count of refusals per event and peer, and the share of the channel they may take;
   - which chain the next line goes into under a lease, and how a decision taken under a lapsed
     lease, or under none, is marked;
   - when the record rotates, by its limits.

   These read the time only through the `Clock` port.

4. **What stays in `stores` is technology.**
   - the writer's thread and its channel;
   - the signing thread and its wait on the token;
   - the stores of the filesystem and of PostgreSQL;
   - the checkpoint sources;
   - the export;
   - the check of a checkpoint's signature.

   They call the rules of clause 3 and decide none of their own.

5. **What the core may name.**
   - `serde_json`, which encodes a value, joins the core's crates.
   - So does `time`, for the formatting of an instant it is handed.
   - Reading the clock stays the `Clock` port's. `time`'s reads of the current time count as a
     clock in the structural test.

6. **Nothing an Agent, an operator or a store sees changes.** The move leaves as they are:
   - the audit entries and their lines, byte for byte, and their hashes;
   - the files under `data_dir/audit/` and the database schema;
   - `server audit-verify`, `server pki status` and their output;
   - the `[audit]` and `[audit.export]` keys.

   A change of behaviour must not ride on the move.

7. **No edge is excepted.** The tests of clauses 1 and 2 list no known exception. A change that
   needs an edge they refuse moves the code it needs.

**Out of scope:**

- compiling the PostgreSQL or the S3 adapter out of a build by a Cargo feature;
- the shape of `AuditStore`, among them its file-shaped `rotate` and `current_bytes`;
- the Client's audit record in `fleet-agent`;
- a crate of its own for the stores or for the audit record;
- what [SEC-audit-records-chained](SEC-audit-records-chained.md) decides the record holds.

## Latitude

- The submodules of `domain::audit` and their names: no ADR.
- Where a decision clause 3 does not list lives, such as the writer's batching and its retries:
  no ADR, as long as the core it reaches reads no technology.

## Alternatives considered

- **Move only the two ports.** The smallest move, and clause 2 holds. But the rules of the chain
  stay in an adapter module, the module a reviewer of a backend reads, and are tested through it.
  The human chose the rules into the core as well.
- **The whole writer in the core.** One module would hold the record. The writer runs a thread
  and waits on a channel and on the disk. The core would name `std::thread`, and the structural
  test would need an exception that [DEV-ports-and-adapters](DEV-ports-and-adapters.md) does not
  give.
- **The rule for `listeners` and the planes only.** It closes exactly the gap the ranks leave.
  But it is one list more beside the ranks, and the clean answer to "who may choose a backend"
  is one place, the crate root. The human chose the rule for every group.
- **`stores` ranked above the planes,** in a superseding restatement of
  [SRV-server-grouped-and-ranked](SRV-server-grouped-and-ranked.md). The ranks alone would keep
  the planes out. But `stores` names `domain` for its ports, and a group at the top could name
  both planes. A rank says what a group may name, not who may name it. The rule here says the
  latter, with a supersession of a large ADR avoided.
- **A crate of its own for the stores.** The compiler would hold clause 1. It adds a manifest, a
  public interface and a build for no release or operation need
  ([DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md)).
- **Cargo features for PostgreSQL and S3.** A build without them would carry neither. It keeps
  the planes free of an adapter only in the build that lacks it, and decides nothing in the build
  that has them. It is a decision of its own, left out of scope.
- **The line rendered in the adapter, its hash in the core.** It keeps `serde_json` out of the
  core. But the hash covers the line as written, so its form is a rule of the chain. Half of it
  would sit in each module.
- **No decision.** The planes stay free of adapters by habit only, and the audit's rules stay
  among the adapters.

## Sources / Prior art

- The catalogue entry
  [ports and adapters](../../.agents/skills/propose-adr/concepts/ports-and-adapters.md) of the
  `propose-adr` skill, and its sources:
  - Alistair Cockburn, *Hexagonal Architecture* —
    <https://alistair.cockburn.us/hexagonal-architecture/>: the core, the ports it owns, and the
    adapters that plug into them.
  - Robert C. Martin, *The Clean Architecture* —
    <https://blog.cleancoder.com/uncle-bob/2012/08/13/the-clean-architecture.html>: the
    dependency rule, source code dependencies point inward only.
- [SRV-server-grouped-and-ranked](SRV-server-grouped-and-ranked.md),
  [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md),
  [SEC-audit-records-chained](SEC-audit-records-chained.md) and
  [DEV-ports-and-adapters](DEV-ports-and-adapters.md), as they stand.
- The paths that name `stores` in `crates/fleet-server/src/` outside `#[cfg(test)]`, the public
  traits `stores` declares, and the imports of `crates/fleet-server/src/stores/audit_log.rs`, read
  at `main` c8419fbf4.
- The crate list and the prefixes of the core in
  `crates/fleet-core/tests/dependency_direction.rs`, at the same commit.

## Consequences

- Positive: the planes and `listeners` work over every backend by a test, not by habit; a use case
  cannot bind to PostgreSQL by accident.
- Positive: a new backend finds every port it implements in `domain`, the audit record's
  included, and changes nothing outside `stores` and the crate root.
- Positive: the audit's rules are tested without a store, and the filesystem and the PostgreSQL
  store are held to the same functions.
- Positive: `stores` holds adapters alone, as its group says.
- Negative / trade-offs: the code of the record moves between two modules. The tests that
  [SEC-audit-records-chained](SEC-audit-records-chained.md) cites move with it, and its
  *Applies to* names `stores/audit_log.rs` for `verify` until a normalization moves the path.
- Negative / trade-offs: every `feat/` branch rebases over the move once.
- Negative / trade-offs: `serde_json` and the formatting of `time` widen what the core may name.
- Follow-ups: the paths of the moved code in the ADRs, at the next normalization; Cargo features
  for the backends, if a build without them is wanted.

## Enforcement

Two tests in
[`crates/fleet-core/tests/dependency_direction.rs`](../../crates/fleet-core/tests/dependency_direction.rs)
will carry `Verifies: SRV-stores-only-behind-ports`.

- `only_the_crate_root_names_the_stores` reads every module of `fleet-server` outside
  `#[cfg(test)]`. It fails when a module of a group other than `stores` names `stores` or anything
  below it, by path, `use` or a re-export of the crate (clauses 1, 7).
- `the_stores_declare_no_port` fails when a module under `stores` declares a `pub` trait (clauses
  2, 7).

The roles' test already holds clauses 3 and 5 once `domain::audit` and its submodules are core in
the role table. The crate list and the prefixes of the core gain `serde_json` and `time`, and the
list of clocks gains `time`'s reads of the current time.

The tests that [SEC-audit-records-chained](SEC-audit-records-chained.md) cites move with the code
they test and keep their assertions, the lines and hashes they expect among them. They decide
clause 6.

**Not mechanically decidable:** which decisions of the writer count as rules (clauses 3 and 4).
A test sees where a function lives, not whether it decides. Review checks that `stores::audit_log`
and `stores::checkpoint` decide nothing the record's rules hold.
