# SRV-server-grouped-by-concern: The Server's modules are grouped by concern, and each group is reached through its root

- **Status:** 🟢 accepted
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** the module structure of `crates/fleet-server/src/` outside `#[cfg(test)]`: its groups, their roots and their ranks, the wiring in `lib.rs` and `main.rs`, the group table and the roles in `crates/fleet-core/tests/dependency_direction.rs`, and `docs/ARCHITECTURE.md`

## Context

The Server must run as one process on one host and as several instances on Kubernetes that share
PostgreSQL and an object store (G-19, G-20). It serves two planes: the Agent plane speaks OpAMP,
enrols hosts and delivers configurations and packages (G-1, G-10, G-17, G-18). The Operator plane
serves the REST API and the bundled UI, which any other UI can replace (G-5). An instance may open
one plane alone ([SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md)).

Each of these concerns was apart in the code before the groups:

- one storage port per domain, with adapters for the filesystem, PostgreSQL and S3
  ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
- the protocol in a crate of its own without state
  ([DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md));
- one use-case module per plane, between its endpoints and the core, which clause 4 keeps;
- the contexts of `fleet` ranked
  ([SRV-fleet-contexts-call-by-rank](SRV-fleet-contexts-call-by-rank.md)).

The crate did not show them. Its `src/` held about 45 top-level modules side by side: the
endpoints of both planes, the use cases, the certificate authority, the stores and their adapters,
the audit record and the instance's lease. A reader who asked what the Operator plane consists of,
or what belongs to admission, found no directory that answered. Only the table in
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

The move of #302 cut the first three. Moving each configuration section into the group that
reads it cut the fourth, and the group test lists no exception since.

The catalogue entry
[modular monolith](../../.agents/skills/propose-adr/concepts/modular-monolith.md)
fits when parallel work needs boundaries a ticket can stay inside, which the four `feat/` branches
and the parallel sessions on this crate need. It does not fit a system with one area of domain;
the Server has several, which grow apart: OpAMP delivery, admission and certificates, storage, the
operator's surface. The rule it gives a test to decide is that no module names another module's
internals, only its public interface.

A separate crate for the Operator plane was weighed against
[DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md). No release, operation or build
needs it apart: both planes ship in one binary and one image.

## Decision

We will group the modules of `fleet-server` by concern into directories, each reached from outside
only through the modules its root declares, and let a group name only the groups ranked below it.

1. **The groups.** From the bottom:

   | Rank | Group | Concern | Holds |
   |---|---|---|---|
   | 1 | `domain` | values and ports without a plane | `configs`, `deployments`, `packages`, `floors`, `labels`, `listing`, `changed`, `blobs`, `agent_store`, `audit`, `time` with the ports of time (`Clock`, `Elapsed`), the Agent record's values (`Transport`, `Assignment`), and `lease` with the lease's proof and the planes an instance opens |
   | 2 | `trust` | admission, certificates, revocation | `ca`, `pki`, `pkcs11`, `bootstrap`, `enrolment`, `enrolment_token`, `revocation`, `throttle`, `agent_rate`, `token_secrets`, `signing` with the signing ports (`CertificateSigner` with `KeyKind` and `UseCase`, the checkpoint signer's port), and `sections` |
   | 3 | `fleet` | OpAMP delivery: sessions, placement, rollout, approval | `fleet` and its contexts, among them `ownership`, what one instance holds of the Agents it carries |
   | 4 | `stores` | the adapters of the storage ports and the audit record | `fs`, `postgres`, `s3`, `bridge`, `audit_log`, `audit_export`, `checkpoint`, `sections` |
   | 5 | `listeners` | how a plane is served: TLS, sockets, shared answers | `tls`, `listen`, `answers`, `sections` |
   | 6 | `agent_plane` | the Agent plane's endpoints and use cases | `transport`, `agent_cases` |
   | 6 | `operator_plane` | the Operator plane's endpoints and use cases | `api` with one submodule per resource, `operator_cases`, `credentials`, `sections` |
   | 7 | the crate root | composition and the program | `lib`, `main`, `instance`, `config`, `migrate`, `clock`, `test_support` |

   `docs/ARCHITECTURE.md` names the groups in this order and what each holds. A group's `sections`
   holds the sections of `server.toml` that the group reads; `config` composes them.

2. **A group is reached through the modules its root declares.** The root module (`<group>.rs` or
   `<group>/mod.rs`) declares the group's modules, the modules of the table above, as the
   group's interface. Outside a group, code names the root, those modules, and what they declare
   public, and nothing below them: a module that one of them declares in turn, such as a file of
   the PostgreSQL or the filesystem adapter, is private to the group. A group's modules may name
   each other.

3. **A group names only the groups below it.** The two planes share rank 6 and never name each
   other. The crate root may name every group. A test of a group may name what the test needs.

4. **Each plane is reached through its use cases:**
   - The root of `agent_plane` offers `AgentCases`, every operation the Agent plane performs:
     admission, a report, a certificate request, an enrolment, a download, and the Gateways' read
     of the revocation list. The root of `operator_plane` offers `OperatorCases`, every operation
     the REST API, the bundled UI and any later Operator-plane endpoint perform. Each is one type,
     its methods the plane's operations.
   - A plane's endpoints call their own plane's use cases and nothing else that holds state. They
     name none of: `AppState`, `ConfigStore`, `DeploymentStore`, `PackageStore`,
     `PackageOffering`, `Enrolment`, `Revocations`, `BootstrapCertificates`, `Throttle`,
     `AgentRate`, the ports `Audit` and `CertificateSigner`, and every such type added later.
   - The endpoints may name the values of the groups below to map them to JSON or protobuf. A use
     case does not copy them into types of its own.
   - A plane's use cases name neither the other plane's use cases nor an endpoint, their own
     plane's included.
   - An operation both planes need is a method of a group below that each plane's use cases call.
     Audit, the throttle, the rate limits and the revocation check stay below the planes.
   - The crate root builds the state once and hands each router its own plane's use cases alone.
     A test may construct a plane's use cases over a state of its choosing.

5. **The ranks of `fleet` stand.** Its contexts keep the order
   [SRV-fleet-contexts-call-by-rank](SRV-fleet-contexts-call-by-rank.md) decides, inside the
   group.

6. **The roles stand.** Each module keeps its role in the dependency direction: a module of the
   core does not become an adapter because it moved, nor the reverse. A group may hold both.

7. **A move changes nothing an Agent or an operator sees:** not the REST API and its OpenAPI
   document, the OpAMP exchange and the capabilities, the audit entries, the files under
   `data_dir`, nor the database schema. A change of behaviour does not ride on a move.

8. **No edge is excepted.** The group test lists no known exception. A change that needs an edge
   the rule refuses moves the code it needs, rather than listing the edge.

**Out of scope:**

- a crate of its own for any group;
- splitting `AppState`;
- a third plane, which a later ADR adds as a group of rank 6, and an MCP endpoint;
- host telemetry in the UI: logs, traces and metrics per host, read from ClickHouse and drawn with
  uPlot. It conflicts with the specification's Non-Goal "Being a telemetry backend" and needs a
  specification change first. If it is taken up, its first check is whether an Agent's own
  telemetry carries its Instance UID. Only then can it be filtered per host;
- the configuration's file format and its keys
  ([SRV-configuration-toml-and-environment](SRV-configuration-toml-and-environment.md)).

## Latitude

- The modules inside a group and their names: no ADR.
- Whether a group's root re-exports a type or offers a function in front of it: no ADR.
- Where a new module goes: the group whose concern it serves, decided in its change and named in
  `docs/ARCHITECTURE.md`.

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
- **Directories only, without a rule.** It reads better and keeps nothing: the drift the Context
  names happened while every module was side by side, and it would happen again inside folders.
- **Two use-case layers beside the groups,** the record before this one, which put one
  use-case module per plane between its endpoints and the core, with a list of modules per plane.
  Kept beside a rank of groups, it would be two tables a reviewer keeps in step. In one ADR, a
  plane's use cases are its group's root, one rule; its clauses are clauses 4 and 7.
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
  ([SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md)), but adds a second
  artifact, image and release path, and a separate signing or admission service would add a
  network boundary for no current requirement.
- **`api.rs` split into routes, views and the OpenAPI document,** as this record first named the
  follow-up. A resource's handler and its bodies would sit in two files; the human chose one module
  per resource instead (2026-12-12).
- **A crate per plane, or per group.** It would make the boundary a crate boundary that the
  compiler holds. It adds manifests, a public API per crate, and builds, for no release or
  operation need ([DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md)). The groups
  are where a cut would go if one ever appears.
- **Group by layer** (endpoints, use cases, core, adapters). It cuts across the concerns: the
  Operator plane's endpoint and its use cases would stay apart, and the question what the plane
  consists of would still have no one answer.
- **No change.** The table in the test keeps the planes apart, but nothing keeps the other edges,
  and the crate's tree keeps answering no question about its concerns.

## Sources / Prior art

- Catalogue entry [modular monolith](../../.agents/skills/propose-adr/concepts/modular-monolith.md),
  and its sources: Kamil Grzybek, *Modular Monolith: A Primer*
  (<https://www.kamilgrzybek.com/blog/posts/modular-monolith-primer>).
- The Rust reference on visibility and privacy
  (<https://doc.rust-lang.org/reference/visibility-and-privacy.html>): a private submodule is
  reachable from its parent and the parent's descendants only, and a private module cannot be
  re-exported. The compiler therefore holds clause 2 for the modules below a group's interface
  once they are declared without `pub`, and rules out a flat facade without item-by-item
  re-exports.
- The edges in the Context, read from `crates/fleet-server/src/` at `main` ec93524cc outside
  comments and `#[cfg(test)]`.

## Consequences

- Positive: the tree answers what a plane, admission or storage consists of; a reviewer of one
  group reads its root and the roots it names.
- Positive: a ticket stays inside a group, and parallel sessions collide less.
- Positive: the compiler holds the private part of clause 2, and the test holds clause 3.
- Negative / trade-offs: one large move. Every `feat/` branch rebases over it once, and every
  path in `docs/` and the ADRs that names a moved file changes.
- Negative / trade-offs: a group's interface is its modules, not a list of items: a `pub` item
  of one of them is reachable from every group above, and narrowing it is the module's own
  visibility.
- Follow-up: the glossary entry for a group.

## Enforcement

A test in
[`crates/fleet-core/tests/dependency_direction.rs`](../../crates/fleet-core/tests/dependency_direction.rs)
carries `Verifies: SRV-server-grouped-by-concern`. It reads every module of `fleet-server` outside
`#[cfg(test)]` and checks:

- every module belongs to exactly one group of a group table in clause 1's order;
- a path into another group names its root or a module its root declares, nothing below (clause 2);
- a path names only a group of a lower rank, and neither plane names the other (clause 3), with
  no exception listed (clause 8).

`each_plane_reaches_the_core_through_its_own_use_cases` stays, citing this ADR for clause 4, with
its table of state-holding types kept by hand. The ranks of `fleet` keep their own test
(clause 5), and the roles theirs (clause 6). The tests of the REST API and the OpAMP exchange
decide clause 7; the move leaves them unchanged.
