# SRV-server-grouped-by-concern: The Server's modules are grouped by concern, and each group is reached through its root

- **Status:** 🟢 accepted
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** the module structure of `crates/fleet-server/src/` outside `#[cfg(test)]`: its groups, their roots and their ranks, the wiring in `lib.rs` and `main.rs`, the group table and the roles in `crates/fleet-core/tests/dependency_direction.rs`, and `docs/ARCHITECTURE.md`
- **Supersedes:** [SRV-two-use-case-layers](SRV-two-use-case-layers.md)

## Context

The Server must run as one process on one host and as several instances on Kubernetes that share
PostgreSQL and an object store (G-19, G-20). It serves two planes: the Agent plane speaks OpAMP,
enrols hosts and delivers configurations and packages (G-1, G-10, G-17, G-18). The Operator plane
serves the REST API and the bundled UI, which any other UI can replace (G-5). An instance may open
one plane alone ([SRV-instance-opens-chosen-planes](SRV-instance-opens-chosen-planes.md)).

Each of these concerns is already apart in the code:

- one storage port per domain, with adapters for the filesystem, PostgreSQL and S3
  ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
- the protocol in a crate of its own without state
  ([DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md));
- one use-case module per plane, between its endpoints and the core
  ([SRV-two-use-case-layers](SRV-two-use-case-layers.md));
- the contexts of `fleet` ranked
  ([SRV-fleet-contexts-call-by-rank](SRV-fleet-contexts-call-by-rank.md)).

The crate does not show them. Its `src/` holds about 45 top-level modules side by side: the
endpoints of both planes, the use cases, the certificate authority, the stores and their adapters,
the audit record and the instance's lease. A reader who asks what the Operator plane consists of,
or what belongs to admission, finds no directory that answers. Only the table in
`dependency_direction.rs` and the prose of `docs/ARCHITECTURE.md` answer it.

Every module can name every other. Today's edges show where that has led:

- shared values and ports live in the root of `fleet` (`Clock`, `Elapsed`, `CertificateSigner`,
  `Transport`, `Assignment`, `KeyKind`, `UseCase`). The revocation list, the throttle, the
  package store and the bootstrap certificates name `fleet` for them, below which they belong;
- the audit record on disk and the S3 adapter name the instance's lease (`instance::Held`,
  `instance::Proof`), which the composition root holds;
- the PKCS#11 adapter and the `pki` module name `checkpoint` for the checkpoint signer's port;
- the certificate authority, the listeners' TLS and the PKCS#11 adapter name `config` for their
  sections, while `config` names them for their defaults.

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

   | Rank | Group | Concern | Holds today's |
   |---|---|---|---|
   | 1 | `domain` | values and ports without a plane | `configs`, `deployments`, `packages`, `floors`, `labels`, `listing`, `changed`, `blobs`, `agent_store`, `audit`, and from the root of `fleet` the ports of time (`Clock`, `Elapsed`) and the Agent record's values (`Transport`, `Assignment`), and the lease's proof |
   | 2 | `trust` | admission, certificates, revocation | `ca`, `pki`, `pkcs11`, `bootstrap`, `enrolment`, `enrolment_token`, `revocation`, `throttle`, `agent_rate`, `token_secrets`, and the signing ports: `CertificateSigner` with `KeyKind` and `UseCase` from the root of `fleet`, the checkpoint signer's port |
   | 3 | `fleet` | OpAMP delivery: sessions, placement, rollout, approval | `fleet` and its contexts |
   | 4 | `stores` | the adapters of the storage ports and the audit record | `fs`, `postgres`, `s3`, `bridge`, `audit_log`, `audit_export`, `checkpoint` |
   | 5 | `listeners` | how a plane is served: TLS, sockets, shared answers | `tls`, `listen`, `answers` |
   | 6 | `agent_plane` | the Agent plane's endpoints and use cases | `transport`, `agent_cases` |
   | 6 | `operator_plane` | the Operator plane's endpoints and use cases | `api` and its submodules, `operator_cases`, `credentials` |
   | 7 | the crate root | composition and the program | `lib`, `main`, `instance`, `config`, `migrate`, `clock`, `test_support` |

   `docs/ARCHITECTURE.md` names the groups in this order and what each holds.

2. **A group is reached through the modules its root declares.** The root module (`<group>.rs` or
   `<group>/mod.rs`) declares the group's modules, today's modules of the table above, as the
   group's interface. Outside a group, code names the root, those modules, and what they declare
   public, and nothing below them: a module that one of them declares in turn, such as a file of
   the PostgreSQL or the filesystem adapter, is private to the group. A group's modules may name
   each other.

3. **A group names only the groups below it.** The two planes share rank 6 and never name each
   other. The crate root may name every group. A test of a group may name what the test needs.

4. **Each plane is reached through its use cases** (carried from
   [SRV-two-use-case-layers §1–§5](SRV-two-use-case-layers.md)):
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
   - An operation both planes need is a method of a group below that each plane's use cases call.
     Audit, the throttle, the rate limits and the revocation check stay below the planes.
   - The crate root builds the state once and hands each router its own plane's use cases alone.
     A test may construct a plane's use cases over a state of its choosing.

5. **The ranks of `fleet` stand.** Its contexts keep the order
   [SRV-fleet-contexts-call-by-rank](SRV-fleet-contexts-call-by-rank.md) decides, inside the
   group.

6. **The roles stand.** Each module keeps its role in the dependency direction: a module of the
   core does not become an adapter because it moved, nor the reverse. A group may hold both.

7. **The move changes nothing an Agent or an operator sees** (carried from
   [SRV-two-use-case-layers §6](SRV-two-use-case-layers.md)): not the REST API and its OpenAPI
   document, the OpAMP exchange and the capabilities, the audit entries, the files under
   `data_dir`, nor the database schema. A change of behaviour does not ride on the move.

8. **The edges a move cannot cut stay listed.** A move that cannot cut an edge the Context names
   without changing code lists it in the test as a known exception. Each exception names the
   follow-up that cuts it. No exception is added after the move.

**Out of scope:**

- a crate of its own for any group;
- splitting `AppState`, or `api.rs` into routes, views and the OpenAPI document; the follow-ups
  do;
- a third plane, which a later ADR adds as a group of rank 6;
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
- **Extend SRV-two-use-case-layers instead of superseding it.** Its rule would stand beside this
  one: a list of modules per plane next to a rank of groups, two tables a reviewer keeps in step.
  Carried into one ADR, a plane's use cases are its group's root, one rule.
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
- [SRV-two-use-case-layers](SRV-two-use-case-layers.md), whose decision this ADR
  carries in its clauses 4 and 7.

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
- Negative / trade-offs: the known exceptions of clause 8 stay until their follow-ups land.
- Follow-ups: moving each configuration section to the group that reads it, so that `config`
  composes them and no group below names `config`; the ownership of a held Agent out of
  `fleet::held` into a context of its own; `api.rs` split into routes, views and the OpenAPI
  document inside `operator_plane`; the glossary entry for a group.

## Enforcement

A test in
[`crates/fleet-core/tests/dependency_direction.rs`](../../crates/fleet-core/tests/dependency_direction.rs)
carries `Verifies: SRV-server-grouped-by-concern`. It reads every module of `fleet-server` outside
`#[cfg(test)]` and checks:

- every module belongs to exactly one group of a group table in clause 1's order;
- a path into another group names its root or a module its root declares, nothing below (clause 2);
- a path names only a group of a lower rank, and neither plane names the other (clause 3), except
  the listed exceptions of clause 8, each with its follow-up; an exception that no longer occurs
  fails the test, so the list only shrinks.

`each_plane_reaches_the_core_through_its_own_use_cases` stays, citing this ADR for clause 4, with
its table of state-holding types kept by hand. The ranks of `fleet` keep their own test
(clause 5), and the roles theirs (clause 6). The tests of the REST API and the OpAMP exchange
decide clause 7; the move leaves them unchanged.
