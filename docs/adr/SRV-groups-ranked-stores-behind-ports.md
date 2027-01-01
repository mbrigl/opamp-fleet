# SRV-groups-ranked-stores-behind-ports: The Server's modules are grouped by concern and ranked, as are the contexts of its fleet core, and its storage is reached only through the core's ports

- **Status:** 🟢 accepted
- **Date:** 2026-12-19
- **Deciders:** Markus Brigl
- **Applies to:** the module structure of `crates/fleet-server/src/` outside `#[cfg(test)]`: its groups, their roots and their ranks, the contexts of `fleet` in `crates/fleet-server/src/fleet.rs` and `crates/fleet-server/src/fleet/` and their ranks, the wiring in `lib.rs`, `program.rs`, `files.rs` and `main.rs`, every module there that names `stores`, the adapters and their wiring in `crates/fleet-server-ha/src/`, the ports `AuditStore` and `CheckpointSource`, the audit record's port and rules in `crates/fleet-server/src/domain/audit.rs` and its submodules, `crates/fleet-server/src/stores/audit_log.rs`, `crates/fleet-server/src/stores/checkpoint.rs`, the core crates and prefixes, the group table, the rank table, the group test and the roles in `crates/fleet-protocol/tests/dependency_direction.rs`, and `docs/ARCHITECTURE.md`

## Context

The Server must run as one process on one host and as several instances on Kubernetes that share
PostgreSQL and an object store (G-19, G-20). It serves two planes: the Agent plane speaks OpAMP,
enrols hosts and delivers configurations and packages (G-1, G-10, G-17, G-18). The Operator plane
serves the REST API and the bundled UI, which any other UI can replace (G-5). An instance may open
one plane alone ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)).

Several concerns are apart in the code:

- one storage port per domain, with adapters for the filesystem, PostgreSQL and S3
  ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
- the protocol in a crate of its own without state
  ([DEV-shared-communication-libraries](DEV-shared-communication-libraries.md));
- one use-case module per plane, between its endpoints and the core;
- the contexts of the core module `fleet`.

Without groups, the crate's `src/` held about 45 top-level modules side by side: the endpoints of
both planes, the use cases, the certificate authority, the stores and their adapters, the audit
record and the instance's lease. A reader who asked what the Operator plane consists of, or what
belongs to admission, found no directory that answered. Only the table in
`dependency_direction.rs` and the prose of `docs/ARCHITECTURE.md` answered it.

Every module could name every other. The edges at `main` ec93524cc showed where that had led:

- shared values and ports lived in the root of `fleet` (`Clock`, `Elapsed`, `CertificateSigner`,
  `Transport`, `Assignment`, `KeyKind`, `UseCase`). The revocation list, the throttle, the
  package store and the bootstrap certificates named `fleet` for them, below which they belong;
- the audit record on disk and the S3 adapter named the instance's lease (`instance::Held`,
  `instance::Proof`), which the composition root holds;
- the PKCS#11 adapter and the `pki` module named `checkpoint` for the checkpoint signer's port;
- the certificate authority, the listeners' TLS and the PKCS#11 adapter named `config` for their
  sections, while `config` named them for their defaults.

The move of #302 cut the first three. Moving each configuration section into the group that reads
it cut the fourth, and the group test lists no exception.

[DEV-ports-and-adapters](DEV-ports-and-adapters.md) leaves the internal structure of the core
open, and with it whether the system has one core or several bounded contexts. The core module
`fleet` has seven submodules, its contexts:

- `placement`: the Agents of a Client under its Client Agent;
- `ownership`: what one instance holds of the Agents it carries;
- `delivery`: Packages in the fleet;
- `rollout`: Configurations, Deployments and rollouts;
- `views`: the views of the fleet;
- `session`: the round of an Agent's report;
- `approval`: enrolment and certificates.

The module root keeps the state, its construction and limits, the lease, the reads of the fleet and
the types the contexts share. Every context is an `impl AppState` block over one shared state: the
fleet under one lock, the stores, the services. A context takes the root's items by name through
`use super::{…}`. It reaches the others by calling their methods on `self` or naming their types by
path. Without a rule, a context that needs a method of another calls it, and cycles grow between
the contexts.

The contexts are close to an order. Where a dependency pointed up, the method or type moved down
to a context that its callers may name. Each helper went to a file that already binds it, so the
ADRs that bind a file by their *Applies to* still bind it:

- `fleet/approval.rs` holds the issuing of certificates. Four ADRs bind it by that file:
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md),
  [SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md),
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md) and
  [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md). `session` therefore ranks
  above `approval` and calls its `issue`.
- `fleet/approval.rs` also holds the helpers of the round's answers, `bad_request` and
  `unavailable`, and two constants of the enrolment's refusals.
  [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) binds every
  `Unavailable` reply in `fleet/session.rs` and `fleet/approval.rs`. CLT-modes-and-gateway-bounds
  binds the two constants by `fleet/approval.rs`.
- `fleet/ownership.rs` holds the persist path `persist_if_dirty`, `end_session` and `take_labels`.
  [SRV-instances-share-one-database](SRV-instances-share-one-database.md) binds the persist path by
  that file.
- The module root `fleet.rs` holds `compose_settings_offer`.
  [SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md) binds the
  composition of the settings offer by `fleet.rs` and `fleet/session.rs`.

The catalogue entry
[modular monolith](../../.agents/skills/propose-adr/concepts/modular-monolith.md) fits when
several areas of the domain grow at different speeds, when parallel work needs boundaries a ticket
can stay inside, or when a later split into services would cut along them. The four `feat/`
branches and the parallel sessions on this crate need such boundaries. It does not fit a system
with one area of domain, nor one where every use case crosses all areas: the boundary is then
drawn in the wrong place or not yet known. The rule it gives a test to decide is that no module
names another module's internals, only its public interface.

- Across the crate, the Server has several areas, which grow apart: OpAMP delivery, admission and
  certificates, storage, the operator's surface. Groups with their roots as interfaces fit.
- Inside `fleet`, both conditions hold in part. The areas differ, and the glossary keeps their
  terms apart. But the round of an Agent's report crosses `ownership`, `placement`, `rollout`,
  `delivery` and `approval` under one lock. State of its own per context would cut through the
  atomicity that lock gives. A rank without state per context fits.

No current goal or quality goal of the specification asks for the boundaries inside `fleet`. No
split into services or parallel work on `fleet` is planned. That part serves evolvability
([`AGENTS.md` §1](../../AGENTS.md#1-principles)). A reviewer sees from a change which contexts it
can affect, and a later decision on state per context finds boundaries without cycles. A reader
would take some of its results for a mistake: a method moved down into a context that does not seem
to own it, a type of a view kept in `rollout`, the helpers of the round's answers in `approval`,
and its persist path in `ownership`.

A separate crate for the Operator plane was weighed against
[DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md). No release, operation or build
needs it apart: each program of the Server, and its image, carries both planes.

### The storage behind the core's ports

Which backend serves is a choice of the configuration. The code that serves the fleet must work the
same over each, and a new backend must not touch it.
[DEV-ports-and-adapters](DEV-ports-and-adapters.md) puts the ports in the core and the adapters at
the edge.

The ranks alone keep the planes from no adapter. `domain`, `trust` and `fleet` rank below `stores`
and cannot name it. `listeners` and both planes rank above it and could name every adapter in it. A
use case that called an adapter directly would work over one backend only. None did at `main`
c8419fbf4, and nothing held that.

The audit record's core sat in an adapter there. The port every security decision is recorded
through, `Audit`, was in `domain::audit`. Behind it, the storage port `AuditStore`, the port
`CheckpointSource`, and the rules [SEC-audit-records-chained](SEC-audit-records-chained.md) decides
were in `stores`. So the audit record was the one store whose rules were tested through an adapter
module, and whose port a new backend found among the adapters.

The catalogue entry
[ports and adapters](../../.agents/skills/propose-adr/concepts/ports-and-adapters.md)
gives the rule a test decides: no module of the core imports an adapter or a technology. It
leaves to review a port no wider than its callers need and a core free of an adapter's
vocabulary. [DEV-ports-and-adapters](DEV-ports-and-adapters.md) leaves open what counts as a
technology: the code and its structural test show it.

The line of an audit entry is built with `serde_json`, and its instant is formatted with `time`.
Neither reads a file, a socket, a process or a clock: one encodes a value, the other formats an
instant it is handed.

The human chose, on 2026-12-19:

- the ports and the rules of the audit record move into the core, and the threads stay adapters;
- every group but `stores` itself names no adapter, so that only the crate root chooses one;
- both are one ADR, since both gaps are the same rule.

## Decision

We will rank the Server's modules in groups by concern, and the contexts of `fleet`, each naming
only lower ranks, with the storage adapters named by the crate root alone.

### The groups and the contexts

1. **The groups.** From the bottom:

   | Rank | Group | Concern | Holds |
   |---|---|---|---|
   | 1 | `domain` | values and ports without a plane | `configs`, `deployments`, `packages`, `floors`, `labels`, `listing`, `changed`, `blobs`, `agent_store`, `audit`, `time` with the ports of time (`Clock`, `Elapsed`), the Agent record's values (`Transport`, `Assignment`), and `lease` with the lease's proof and the planes an instance opens |
   | 2 | `trust` | admission, certificates, revocation | `ca`, `pki`, `pkcs11`, `bootstrap`, `enrolment`, `enrolment_token`, `revocation`, `throttle`, `agent_rate`, `token_secrets`, `signing` with the signing ports (`CertificateSigner` with `KeyKind` and `UseCase`, the checkpoint signer's port), `error`, and `sections` |
   | 3 | `fleet` | OpAMP delivery: sessions, placement, rollout, approval | `fleet` and its contexts, among them `ownership`, what one instance holds of the Agents it carries |
   | 4 | `stores` | the adapters of the storage ports and the audit record | `fs`, `audit_log`, `audit_export`, `checkpoint`, `sections` |
   | 5 | `listeners` | how a plane is served: TLS, sockets, shared answers | `tls`, `listen`, `answers`, `sections` |
   | 6 | `agent_plane` | the Agent plane's endpoints and use cases | `transport`, `agent_cases` |
   | 6 | `operator_plane` | the Operator plane's endpoints and use cases | `api` with one submodule per resource, `operator_cases`, `credentials`, `sections` |
   | 7 | the crate root | composition and the program | `lib`, `main`, `os`, `program`, `files`, `instance`, `config`, `migrate`, `clock`, `test_support` |

   - `docs/ARCHITECTURE.md` must name the groups in this order and what each holds.
   - A group's `sections` holds the sections of `server.toml` that the group reads. `config`
     composes them.
   - `fleet-server-ha` stands above the groups, and no group names it. It holds the adapters of
     PostgreSQL and S3 with their `bridge`, and the lease
     ([SRV-ha-server-own-crate §2](SRV-ha-server-own-crate.md)).

2. **A group is reached through the modules its root declares.**
   - The root module (`<group>.rs` or `<group>/mod.rs`) declares the group's modules, the modules
     of the table in clause 1, as the group's interface.
   - Code outside a group may name the root, those modules, and what they declare public.
   - Code outside a group must not name anything below them. A module that one of them declares in
     turn, such as a file of the filesystem adapter, is private to the group.
   - A group's modules may name each other.

3. **A group must name only the groups ranked below it.**
   - The two planes share rank 6 and must never name each other.
   - The crate root may name every group.
   - A test of a group may name what the test needs.

4. **Each plane is reached through its use cases:**
   - The root of `agent_plane` offers `AgentCases`. It carries every operation the Agent plane
     performs: admission, a report, a certificate request, an enrolment, a download, and the
     Gateways' read of the revocation list.
   - The root of `operator_plane` offers `OperatorCases`. It carries every operation the REST API,
     the bundled UI and any later Operator-plane endpoint perform.
   - Each is one type, its methods the plane's operations.
   - A plane's endpoints must call their own plane's use cases and nothing else that holds state.
     They must name none of: `AppState`, `ConfigStore`, `DeploymentStore`, `PackageStore`,
     `PackageOffering`, `Enrolment`, `Revocations`, `BootstrapCertificates`, `Throttle`,
     `AgentRate`, the ports `Audit` and `CertificateSigner`, and every such type added later.
   - The endpoints may name the values of the groups below to map them to JSON or protobuf. A use
     case must not copy them into types of its own.
   - A plane's use cases must name neither the other plane's use cases nor an endpoint, their own
     plane's included.
   - An operation both planes need must be a method of a group below that each plane's use cases
     call. Audit, the throttle, the rate limits and the revocation check stay below the planes.
   - The crate root must build the state once and hand each router its own plane's use cases
     alone. A test may construct a plane's use cases over a state of its choosing.

5. **The roles stand.** Each module keeps its role in the dependency direction. A module of the
   core must not become an adapter because it moved, nor the reverse. A group may hold both.

6. **No edge is excepted.** The group test must list no known exception. A change that needs an
   edge the rule refuses must move the code it needs rather than list the edge.

7. **The ranks of `fleet`.** Inside the group `fleet`, from the bottom: the module root `fleet.rs`,
   `placement`, `ownership`, `delivery`, `rollout`, `views`, `approval`, `session`.
   `docs/ARCHITECTURE.md` must name the contexts in this order.

8. **A context must name only contexts ranked below it.**
   - It must not call a method that another context ranked at or above it defines on `AppState`.
   - It must not name such a context's function, type or constant either. This holds by path,
     through a `use`, and through a re-export of the module root.

9. **The module root of `fleet` is the base.**
   - Every context may use it. The root must not name a context.
   - Its `pub use` of a context's types keeps the public paths. It is not a use by the root's own
     code.
   - A step of construction or a read may need a context's work. It then belongs to that context
     or above it, or to the caller that builds the state.

10. **Every context has a rank before it has code.**
    - The change that adds a submodule of `fleet` must give it a rank in `docs/ARCHITECTURE.md`
      and in the test.
    - The author of a dependency that would point up must resolve it in one of two ways. The
      method or type moves down to where its callers can reach it, or the order of clause 7 is
      revised.
    - The author must not add an exception for one call.

11. **The state stays shared.** The ranks must not split `AppState`, its lock, its stores or its
    services. Every context may read and write every field. What one lock holds together must stay
    under it.

12. **Test code of `fleet` is not ranked.** The `#[cfg(test)]` modules and the test-only module
    `fixtures` may name every context.

13. **Nothing an Agent or an operator sees may change.** A move must leave as they are:
    - the REST API and its OpenAPI document;
    - the OpAMP exchange and the capabilities;
    - the audit entries;
    - the persisted layout: the files under `data_dir` and the database schema.

    A change of behaviour must not ride on a move.

### The storage behind the ports

14. **Only the crate root and `stores` name `stores`.**
    - No module of `domain`, `trust`, `fleet`, `listeners`, `agent_plane` or `operator_plane`
      names `stores` or anything below it. This holds by path, through a `use` and through a
      re-export.
    - The crate root (clause 1) chooses the adapters and hands them to the core as ports.
    - `fleet-server-ha` names adapters as the crate root does, its own and those of `fleet-server`.
    - This adds to clause 3 and changes no rank.
    - A test of any group may name what it needs.

15. **Every storage port is the core's.**
    - `stores` declares no `pub` trait.
    - `AuditStore` and `CheckpointSource` are in `domain::audit`, with the values they speak in.
    - Their shape is not this decision.

16. **The audit record's rules are the core's.** `domain::audit` holds, with the role core:
    - the line an entry is written as, and its hash;
    - `verify` over a chain's lines, and what it finds;
    - the count of refusals per event and peer, and the share of the channel they may take;
    - which chain the next line goes into under a lease, and how a decision taken under a lapsed
      lease, or under none, is marked;
    - when the record rotates, by its limits.

    These read the time only through the `Clock` port.

17. **What stays in `stores` is technology.**
    - the writer's thread and its channel;
    - the signing thread and its wait on the token;
    - the stores of the filesystem and, in `fleet-server-ha`, of PostgreSQL;
    - the checkpoint sources, that of PostgreSQL in `fleet-server-ha`;
    - the export;
    - the check of a checkpoint's signature.

    They call the rules of clause 16 and decide none of their own.

18. **What the core may name.**
    - `serde_json`, which encodes a value, is among the core's crates.
    - So is `time`, for the formatting of an instant it is handed.
    - Reading the clock stays the `Clock` port's. `time`'s reads of the current time count as a
      clock in the structural test.

19. **Nothing an Agent, an operator or a store sees changes.** A move leaves as they are:
    - the audit entries and their lines, byte for byte, and their hashes;
    - the files under `data_dir/audit/` and the database schema;
    - `server audit-verify`, `server pki status` and their output;
    - the `[audit]` and `[audit.export]` keys.

    A change of behaviour must not ride on a move.

20. **No edge is excepted.** The tests of clauses 14 and 15 list no known exception. A change that
    needs an edge they refuse moves the code it needs.

**Out of scope:**

- a crate of its own for any group;
- splitting `AppState`;
- state owned by one context, service types per context, and any change to the lock, the persist
  path or the wake-up of the connections;
- a third plane, which a later ADR adds as a group of rank 6, and an MCP endpoint;
- host telemetry in the UI: logs, traces and metrics per host, read from ClickHouse and drawn with
  uPlot. It conflicts with the specification's Non-Goal "Being a telemetry backend" and needs a
  specification change first. If it is taken up, its first check is whether an Agent's own
  telemetry carries its Instance UID. Only then can it be filtered per host;
- the configuration's file format and its keys
  ([SRV-configuration-toml-and-environment](SRV-configuration-toml-and-environment.md));
- the structure of the other crates;
- compiling an adapter out of a build by a Cargo feature;
- the shape of `AuditStore`, among them its file-shaped `rotate` and `current_bytes`;
- the Client's audit record in `fleet-agent`;
- what [SEC-audit-records-chained](SEC-audit-records-chained.md) decides the record holds.

## Latitude

- The modules inside a group and their names: no ADR.
- Whether a group's root re-exports a type or offers a function in front of it: no ADR.
- Where a new module goes: the group whose concern it serves, decided in its change and named in
  `docs/ARCHITECTURE.md`.
- The submodules of `domain::audit` and their names: no ADR.
- Where a decision clause 16 does not list lives, such as the writer's batching and its retries:
  no ADR, as long as the core it reaches reads no technology.

## Alternatives considered

- **A flat facade: every module of a group private, its root re-exporting each item.** The
  compiler would hold the whole boundary. A Rust module cannot re-export a private module, so
  each of about 380 items would be re-exported one by one; eleven names collide inside a group
  (`IssueError`, `Limits`, `Entry` and others) and would be renamed, and every path would lose
  the module that gives an item its meaning (`domain::Entry` for `audit::Entry`). The human chose
  the modules as the interface instead (2026-12-12).
- **Directories only, with a rank between them.** It is the same move with less re-exporting, but
  a group's internals stay reachable, and the next session reaches past a root without a test
  noticing. The modular monolith's rule is what makes a group's root its interface.
- **Directories only, without a rule, or the split of `fleet` recorded as files alone.** It reads
  better and needs no ADR, but it keeps nothing: nothing holds the direction, cycles grow, and the
  drift the Context names happened while every module was side by side and would happen again
  inside folders.
- **Two use-case layers beside the groups,** which put one use-case module per plane between its
  endpoints and the core, with a list of modules per plane. Kept beside a rank of groups, it would
  be two tables a reviewer keeps in step. In one ADR, a plane's use cases are its group's root,
  one rule: clauses 4 and 13.
- **Two façades per domain** (fleet, packages, enrolment, revocation, and so on, each with an Agent
  and an Operator façade). It is finer, but it multiplies modules and wiring, and the question a
  reviewer asks — what can this plane do — is answered in a dozen places instead of one.
- **Use-case modules that hand out types of their own.** Endpoints would not see the core at all.
  Most such types would copy a core value field by field, and the copies drift. Values cross,
  operations do not.
- **Admission, throttle and rate limits as the transport's own business.** They are what the Agent
  plane does before anything else, and keeping them outside the use cases would leave the endpoint
  naming `Revocations`, `Throttle` and `AgentRate` directly — the reach clause 4 removes.
- **Separate programs per plane**, an OpAMP server and a control server built and released
  apart. It isolates the planes as well as a role per instance does
  ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)), but adds a second
  artifact, image and release path, and a separate signing or admission service would add a
  network boundary for no current requirement.
- **`api.rs` split into routes, views and the OpenAPI document.** A resource's handler and its
  bodies would sit in two files; the human chose one module per resource instead (2026-12-12).
- **A crate per plane, or per group.** It would make the boundary a crate boundary that the
  compiler holds. It adds manifests, a public API per crate, and builds, for no release or
  operation need ([DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md)). The groups
  are where a cut would go if one ever appears.
- **Group by layer** (endpoints, use cases, core, adapters). It cuts across the concerns: the
  Operator plane's endpoint and its use cases would stay apart, and the question what the plane
  consists of would still have no one answer.
- **[Layered](DEV-ports-and-adapters.md#alternatives-considered) inside the core.**
  [DEV-ports-and-adapters](DEV-ports-and-adapters.md) does not choose it; it cuts across the
  domain, where the ranks of `fleet` run along it.
- **No change.** The table in the test keeps the planes apart, but nothing keeps the other edges,
  and the crate's tree keeps answering no question about its concerns.
- **A modular monolith with state per context in `fleet`.** Each context a type that owns its data
  behind a public interface, `AppState` only composing them. It is the catalogue's full form and
  the one a split into services would need, but the round of a report changes the record, its
  placement, its rollout state and its certificate under one lock; owning them apart means a new
  answer to that atomicity, which no current requirement pays for. The ranks are where it would
  cut.
- **A list of the allowed edges between contexts.** Stricter than an order, since `delivery` and
  `placement`, ranked apart, never meet; but every new dependency would be a change of the ADR.
  An order says the same about cycles with one line per context.
- **The module root of `fleet` as base with named exceptions** for its construction and reads that
  use `placement`. Less to move, but an edge the order hides is a cycle through the root.
- **`approval` above `session`.** It leaves fewer names pointing up: the round's call of `issue`
  alone. But resolving that edge moves the issuing of certificates out of `fleet/approval.rs`. The
  four ADRs that bind it by that file would then no longer come into scope for a change to the
  reading of a CSR, until a normalization moved their paths. The helpers move down instead, each
  to a file that already binds it.
- **The helpers of the round's answers in the module root.** One place for what `approval` and
  `session` share, but the persist path calls `ownership`, which the root must not name, and the
  replies would leave the files through which their ADRs bind them.
- **`views` below `rollout`.** `rollout` names three view types, but `views` reads what waits for an
  Agent through `rollout`; the view types are values `rollout` computes and move more easily.
- **Move only the two ports of the audit record.** The smallest move, and clause 15
  would hold. But the rules of the chain would stay in an adapter module, the module a reviewer of
  a backend reads, and be tested through it. The human chose the rules into the core as well.
- **The whole writer in the core.** One module would hold the record. The writer runs a thread
  and waits on a channel and on the disk. The core would name `std::thread`, and the structural
  test would need an exception that [DEV-ports-and-adapters](DEV-ports-and-adapters.md) does not
  give.
- **The rule for `listeners` and the planes only.** It closes exactly the gap the ranks leave.
  But it is one list more beside the ranks, and the clean answer to "who may choose a backend"
  is one place, the crate root. The human chose the rule for every group.
- **`stores` ranked above the planes.** The ranks alone would keep the planes out.
  But `stores` names `domain` for its ports, and a group at the top could name both planes. A rank
  says what a group may name, not who may name it. Clause 14 says the latter.
- **A crate of its own for every store.** The compiler would hold clause 14. The stores on files
  serve both programs, so a crate for them adds a manifest, a public interface and a build for no
  release or operation need. The adapters of PostgreSQL and S3 had that need, and have their crate
  ([SRV-ha-server-own-crate](SRV-ha-server-own-crate.md)).
- **Cargo features for PostgreSQL and S3.** They keep the planes free of an adapter only in the
  build that lacks it, and decide nothing in the build that has them.
- **The line rendered in the adapter, its hash in the core.** It keeps `serde_json` out of the
  core. But the hash covers the line as written, so its form is a rule of the chain. Half of it
  would sit in each module.
- **No rule for the stores.** The planes would stay free of adapters by habit only.

## Sources / Prior art

- The catalogue entry
  [modular monolith](../../.agents/skills/propose-adr/concepts/modular-monolith.md) of the
  `propose-adr` skill, its *Fits when* and *Does not fit* checked against this project above, and
  its sources:
  - Kamil Grzybek, *Modular Monolith: A Primer* —
    <https://www.kamilgrzybek.com/blog/posts/modular-monolith-primer>: modules with their own data
    and public interfaces inside one deployable.
  - Jimmy Bogard, *Vertical Slice Architecture* —
    <https://www.jimmybogard.com/vertical-slice-architecture/>: coupling within a slice, not across
    layers.
  - Martin Fowler, *MonolithFirst* — <https://martinfowler.com/bliki/MonolithFirst.html>: why the
    boundaries are found inside one deployable before they become services.
- The Rust reference on visibility and privacy
  (<https://doc.rust-lang.org/reference/visibility-and-privacy.html>): a private submodule is
  reachable from its parent and the parent's descendants only, and a private module cannot be
  re-exported. The compiler therefore holds clause 2 for the modules below a group's interface
  once they are declared without `pub`, and rules out a flat facade without item-by-item
  re-exports.
- The edges in the Context, read from `crates/fleet-server/src/` at `main` ec93524cc outside
  comments and `#[cfg(test)]`.
- The spec of the split by context in #202, `docs/plan/fleet-by-context/spec.md` as of
  982553e14, which deferred state per context.
- The calls on `self` and the paths between `fleet.rs` and the submodules of
  `crates/fleet-server/src/fleet/` outside `#[cfg(test)]`, counted by method and type name at
  ac31fc719.
- The catalogue entry
  [ports and adapters](../../.agents/skills/propose-adr/concepts/ports-and-adapters.md) of the
  `propose-adr` skill, and its sources:
  - Alistair Cockburn, *Hexagonal Architecture* —
    <https://alistair.cockburn.us/hexagonal-architecture/>: the core, the ports it owns, and the
    adapters that plug into them.
  - Robert C. Martin, *The Clean Architecture* —
    <https://blog.cleancoder.com/uncle-bob/2012/08/13/the-clean-architecture.html>: the
    dependency rule, source code dependencies point inward only.
- The paths that name `stores` in `crates/fleet-server/src/` outside `#[cfg(test)]`, the public
  traits `stores` declares, the imports of `crates/fleet-server/src/stores/audit_log.rs`, and the
  crate list and the prefixes of the core in
  `crates/fleet-core/tests/dependency_direction.rs`, read at `main` c8419fbf4.

## Consequences

- Positive: the tree answers what a plane, admission or storage consists of; a reviewer of one
  group reads its root and the roots it names.
- Positive: a ticket stays inside a group, and parallel sessions collide less.
- Positive: the compiler holds the private part of clause 2, and the tests hold clauses 3 and 8.
- Positive: a change to one context of `fleet` can affect only the contexts above it, which a
  reviewer reads from the order, and a cycle between contexts cannot form.
- Positive: a later decision on state per context, or a split along the planes beyond
  [SRV-instances-share-one-database](SRV-instances-share-one-database.md), starts from boundaries
  that hold.
- Positive: the planes and `listeners` work over every backend by a test, not by habit; a use case
  cannot bind to PostgreSQL by accident.
- Positive: a new backend finds every port it implements in `domain`, the audit record's
  included. A backend on a database or an object store goes into `fleet-server-ha` and changes no
  group of `fleet-server`.
- Positive: `stores` holds adapters alone.
- Positive: the audit's rules are tested without a store, and the filesystem and the PostgreSQL
  store are held to the same functions.
- Negative / trade-offs: `serde_json` and the formatting of `time` widen what the core may name.
- Negative / trade-offs: a group's interface is its modules, not a list of items: a `pub` item
  of one of them is reachable from every group above, and narrowing it is the module's own
  visibility.
- Negative / trade-offs: a linear order ranks contexts that never meet, so a dependency between
  them can point the wrong way for no domain reason and need a move or a new order.
- Negative / trade-offs: methods and types move to where the order lets their callers reach them,
  and a helper goes to a file that already binds it. Either can put it in a context a reader would
  not look in first; the module comment names why.
- Negative / trade-offs: the module root of `fleet` carries the types of the state, so their
  fields are not private to the one context that works on them; clause 11 allows every context to
  reach them.
- Negative / trade-offs: the rank test resolves calls on `self`, `Self::` and `AppState::` in
  `impl AppState` and `impl Trait for AppState` blocks, and review covers what it does not see. It
  does not see a call on another binding of `AppState`, nor a method of a type of the state that a
  context defines and another calls through a field. It does not collect a block written as `impl
  super::AppState` or `impl crate::fleet::AppState`. It resolves `super::` one level off in an
  inline module inside a context.
- Follow-ups: the glossary entry for a group; state per context, when a requirement asks for it.

## Enforcement

Five tests in
[`crates/fleet-protocol/tests/dependency_direction.rs`](../../crates/fleet-protocol/tests/dependency_direction.rs)
decide this ADR. Each carries `Verifies: SRV-groups-ranked-stores-behind-ports`.

`each_server_group_names_only_the_interfaces_of_the_groups_below_it` reads every module of
`fleet-server` outside `#[cfg(test)]` and checks:

- every module belongs to exactly one group of a group table in the order of clause 1;
- a path into another group names its root or a module its root declares, nothing below
  (clause 2);
- a path names only a group of a lower rank, and neither plane names the other (clause 3), with
  no exception listed (clause 6).

`each_plane_reaches_the_core_through_its_own_use_cases` decides clause 4. Its table of state-holding
types is kept by hand. The roles keep their own tests (clause 5).

`each_fleet_context_names_only_the_contexts_ranked_below_it` checks the following:

- It holds a rank table of the module root and the submodules of `fleet`. A submodule of
  `crates/fleet-server/src/fleet/` outside `#[cfg(test)]` without a rank fails (clauses 7, 10).
- Outside `#[cfg(test)]` and `fixtures`, it collects the methods each context defines in its
  `impl AppState` and `impl Trait for AppState` blocks.
- It fails on a call of a method another context defines at or above the caller's rank (clause 8).
  This covers a call on `self`, and a call or function value through `Self::` or `AppState::`.
- It fails on a path, a `use` or a name reached through the root's re-exports that resolves into
  such a context (clauses 8, 9).
- It skips the root's own `pub use` lines and test code (clauses 9, 12).

`only_the_crate_root_names_the_stores` reads every module of `fleet-server` outside `#[cfg(test)]`.
It fails when a module of a group other than `stores` names `stores` or anything below it, by path,
`use` or a re-export of the crate (clauses 14, 20).

`the_stores_declare_no_port` fails when a module under `stores` declares a `pub` trait (clauses 15,
20).

The roles' test holds clauses 16 and 18. `domain::audit` and its submodules are core in the role
table. The crate list and the prefixes of the core name `serde_json` and `time`. The list of clocks
names `time`'s reads of the current time.

Review covers the order of the groups and of the contexts in `docs/ARCHITECTURE.md` and what the
rank test does not see, as *Consequences* lists it.

The tests of the Server, among them those of the REST API and the OpAMP exchange, decide
clause 13. A move leaves them unchanged and green. The tests
[SEC-audit-records-chained](SEC-audit-records-chained.md) cites, the lines and hashes they expect
among them, decide clause 19.

**Not mechanically decidable:** which decisions of the writer count as rules (clauses 16 and 17).
A test sees where a function lives, not whether it decides. Review checks that `stores::audit_log`
and `stores::checkpoint` decide nothing the record's rules hold.
