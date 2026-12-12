# DEV-libraries-by-concern-named-hivevm: The workspace's libraries are cut by concern, named `hivevm-`, free of this project, with typed errors, and versioned with the application

- **Status:** 🟢 accepted
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** the clauses this decision hands to DEV-ten-crates-drivers-apart: the names, versions, placement and dependency rules of the library crates `crates/hivevm-opamp/`, `crates/hivevm-opamp-connect/`, `crates/hivevm-transport/`, `crates/hivevm-tls/`, `crates/hivevm-pki/`, `crates/fleet-util/` and the packers of `crates/fleet-tools/src/package.rs`, the items of `crates/fleet-core/` that leave or enter it, the public interface, rustdoc and error types of every library crate, the crate rules of `crates/fleet-core/tests/dependency_direction.rs`, and every new library crate
- **Supersedes:** [DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md)
- **Role:** toolchain

## Context

**What the human asked for on 2026-12-12.** The human wants a strict separation of the code's
functions, so that parts can be taken out as libraries. The libraries are meant for two uses:
the human's other projects, and publication on crates.io. Both need a stable interface that
names nothing of this product. The human named four areas as candidates:
- process supervision;
- packages and self-update;
- storage backends;
- PKI, the CA and PKCS#11.

**What an analysis of `main` at `0eb35bee7` found.** Three read-only surveys measured the
crates, their modules and the edges between them.
- **The five publishable crates are cut well, but their surface blocks a publication.** The
  crates are `opamp`, `opamp-connect`, `fleet-transport`, `fleet-tls` and `fleet-pki`, and a
  test holds their order. What blocks them:
  - the `fleet-` prefix of three of them;
  - ADR identifiers and links into `docs/adr/` in their rustdoc;
  - the words Server, Client, Gateway and register in that rustdoc;
  - about fifty public functions that return `Result<_, String>`;
  - two `pub use` of a dependency's crate, `zeroize` in `opamp-connect` and `tokio_tungstenite`
    in `fleet-transport`;
  - `fleet_pki::issue::read_key`, which opens a file;
  - a message in `fleet-util`'s `archive` that names `supervisor.toml`.
- **`fleet-util` is cut by who uses an item**
  ([DEV-ten-crates-drivers-apart §16](DEV-ten-crates-drivers-apart.md)). An item moves to
  `fleet-core` when the Server comes to use it, and back when the Server stops. A library's
  boundary has to hold while its users change, so that rule is the opposite of what one needs.
  Two of its items are generic: `nofollow`, the file operations that follow no link, and
  `archive` with `tree`, the unpackers and the links a tree keeps. The packers of the same
  formats sit in `fleet-tools`.
- **`fleet-core` is mostly this project's shared vocabulary:** the host URI, the proofs, the
  package statements, the naming and ending rules, the `supervisor.*` keys and the revocation
  list. A codec sits beside it, `pkcs12`, which seals and opens a PKCS#12 file. An adapter sits
  there too, `pkcs11`, and so do generic helpers: `rate`, `version` with a git build script,
  and `audit_chain`.
- **Code is written twice.** Ed25519 verification of a statement appears four times, in the
  Client, the Server's configuration and `fleet-core`. A private directory is created by three
  copies, in the Server, the Client and the operator tool. The ML-DSA-65 lengths appear in three
  crates.

**No goal of the specification asks for this.** Every goal and quality goal of
[`docs/SPECIFICATION.md`](../SPECIFICATION.md) is about the fleet. On 2026-12-12 the human chose
to add a quality goal through the normalization this ADR travels with. It says that the
protocol, the transport, TLS, certificates, and file and archive handling are libraries that
name nothing of this project, so that another project can take them from the registry. Until
then this ADR is the record of that wish.

**The human's choices on 2026-12-12:**
- one own prefix for all libraries, `hivevm-`;
- the libraries stay in this workspace and are published from it until their interfaces are
  stable;
- the rename comes first, so nothing moves twice;
- errors are `thiserror` enums;
- the libraries carry the application's version, except `hivevm-opamp`, whose version stays the
  Baseline's;
- `fleet-util` is dissolved, and `fleet-core` stays.

The inner layering of the application crates is a separate decision, taken up before the
Client's process supervision is extracted. The survey found 11 of the Client's 13 top-level
modules in one cycle.

**Why a vehicle.** [DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md) decides the
whole crate cut in thirty clauses, and the mechanics supersede an ADR only as a whole. This ADR
supersedes it and carries only what changes, as the vehicles of 2026-12-03, 2026-12-10 and
2026-12-12 did. Once a human accepts it, a normalization does three things. It restates that
record with the clauses below, keeping its identifier and its clause numbers where they stand.
It adds the quality goal to the specification. It then deletes this ADR.

## Decision

We will cut the workspace's libraries by concern, name each `hivevm-<concern>`, keep their
interfaces, documentation and errors free of this project, give each typed errors, and version
them with the application, `hivevm-opamp` keeping the Baseline's version.

1. **The libraries and their names.** A library is a crate another project could use as it
   stands. Each is named `hivevm-<concern>`, its directory `crates/hivevm-<concern>`, its Rust
   name `hivevm_<concern>`:
   - `hivevm-opamp`, formerly `opamp`;
   - `hivevm-opamp-connect`, formerly `opamp-connect`;
   - `hivevm-transport`, formerly `fleet-transport`;
   - `hivevm-tls`, formerly `fleet-tls`;
   - `hivevm-pki`, formerly `fleet-pki`;
   - `hivevm-nofollow`, the file operations that follow no link, formerly
     `fleet_util::nofollow`;
   - `hivevm-archive`, which unpacks a package's artifact and keeps a tree's links, formerly
     `fleet_util::archive` and `fleet_util::tree`. It packs them behind its `pack` feature, with
     the packers of `fleet-tools`. Only the operator tool turns on `pack`.

   Every library sets `publish = true`. The maintainer decides each first `cargo publish`.
2. **A library holds one concern, and an item enters by what it does.** Who uses an item never
   decides its crate. A generic item that a program or `fleet-core` holds today stays where it is
   until a change takes it out. That change names a library under clause 1's form, in a ticket
   that cites this clause. The surveyed candidates are the PKCS#11 adapter, the token bucket, the
   audit chain, the blob store, the OS service and the process runner. None of them is decided
   here.
3. **`fleet-util` is dissolved, and `fleet-core` is this project's shared vocabulary.**
   - `nofollow`, `archive` and `tree` become the libraries of clause 1.
   - The PKCS#12 codec, `fleet_core::pkcs12::file`'s `seal` and `open` over bytes, and the PEM
     writer `pem_block` go to `hivevm-pki` behind its `pkcs12` feature.
   - `password` and `identity`'s `BootstrapIdentity` with its opening go to `fleet-core`.
   - `fleet-core` holds what is this project's and is shared by two of the Server, the Client
     and the operator tool. It is published by none.
4. **A library names nothing of this project.** This holds for its shipped code, its rustdoc,
   its `README.md` and its error messages. None of them names:
   - the product or a `urn:opamp-fleet:` URI;
   - a configuration file or key of this project;
   - the roles Server, Client, Gateway or Supervisor as this project's;
   - an ADR identifier, or a link into `docs/`.

   Why a library chose something stays in `//` comments and in its tests, whose `Verifies:`
   markers cite the record. This widens
   [DEV-ten-crates-drivers-apart §27](DEV-ten-crates-drivers-apart.md) from three crates to
   every library.
5. **A library's errors are its own types.** Every public function of a library that can fail
   returns an error type of that library: an enum that derives `thiserror::Error`, one per crate
   or per module. No public signature returns `String` or `Box<dyn Error>` as its error. A
   variant may carry a dependency's error as its `#[source]`.
6. **A library re-exports no crate and takes bytes, not paths.**
   - No library has a `pub use` of a dependency's crate. A dependency's type in a signature is
     part of the interface and stays.
   - A library opens no file. The exceptions are `hivevm-nofollow` and `hivevm-archive`, whose
     concern is files. `hivevm_pki::issue::read_key` goes to the programs.
7. **Versions follow the application, except the protocol's.**
   - Every library carries the workspace's version, which is the application's.
   - `hivevm-opamp`'s `MAJOR.MINOR` stays the Baseline's, and its patch number stays its own
     ([DEV-ten-crates-drivers-apart §2](DEV-ten-crates-drivers-apart.md)).
   - The registry order of that clause holds with the new names: `hivevm-pki`, `hivevm-tls`,
     `hivevm-transport`, `hivevm-opamp`, `hivevm-opamp-connect`. `hivevm-nofollow` and
     `hivevm-archive` may go at any point.
8. **Libraries depend on libraries alone, in one direction.** No library names a `fleet-` crate.
   The rules of [DEV-ten-crates-drivers-apart §26](DEV-ten-crates-drivers-apart.md) hold under
   the new names. `hivevm-nofollow` and `hivevm-archive` name no workspace crate. `fleet-core`
   names no workspace crate but `hivevm-pki`. The rules of `fleet-util` go.

**Out of scope:**
- the inner layering of `fleet-server`, `fleet-agent` and `fleet-tools`;
- which further libraries are taken out, and when (clause 2);
- the wording of the quality goal, which the normalization drafts with the human;
- a repository of the libraries' own.

## Latitude

None.

## Alternatives considered

- **Keep the `fleet-` names and make only the content neutral.** It is the cheapest option. But
  a name that says "fleet" tells a reader of crates.io that the crate belongs to a product,
  which is what the human wants to avoid.
- **A neutral name per crate, without a common prefix**, such as `x509-mldsa` or
  `hardened-transport`. Such names are easier to find. Each one has to be free on the registry,
  though, and nothing shows that the crates belong together. The human chose the prefix.
- **Rename at the first publication.** Every library carved out before then would move twice, once
  out of its crate and once to its name. The human chose to rename first.
- **Each library in a repository of its own now, or one repository for all libraries.** Either
  gives a release cycle of its own. But every change across the cut would then span two
  repositories while the interfaces still move. The human chose to stay in the workspace until
  they are stable.
- **Each library with its own SemVer.** It shows a library's changes truly. The human chose the
  application's version, which leaves one version to reason about. The cost is that a release
  publishes libraries that did not change.
- **`hivevm-opamp` in step with the application as well.** Its version would then no longer tell
  a user which protocol version it speaks. The human kept the Baseline's.
- **Hand-written error enums.** They need no dependency, but they repeat the `Display` and
  `source` code that `thiserror` derives. `thiserror` is already in the lockfile through the
  dependencies.
- **Keep `fleet-util`'s rule of who shares an item.** It moves items when users change, the
  opposite of a stable boundary (Context).
- **Dissolve `fleet-core` as well.** Its vocabulary is this project's. Moving it into each program
  would write it twice, and moving it into a library would break clause 4.
- **Supersede by a full restatement now.** That means thirty clauses restated outside a
  normalization. The vehicle carries the change at a fraction of the text, as before.

## Sources / Prior art

- The read-only surveys of the Server, the Client and the shared crates, run on 2026-12-12 at
  `0eb35bee7`, with their counts spot-checked:
  - the edges `platform`→`supervisor::process` and `service::manager`→`cli`;
  - the call from `stores/postgres/agent_page.rs` into `fleet::placement`;
  - the three `create_private_dir`.
- [DEV-ten-crates-drivers-apart](DEV-ten-crates-drivers-apart.md): clauses 2, 11, 16, 17 and 24
  to 27.
- The Cargo book, *The Manifest Format*, on `package.name` and the `[lib] name` derived from it;
  crates.io's policy that names are first come, first served. Whether the `hivevm-` names are free
  was not checked.
- `thiserror` 2.0, already in `Cargo.lock`.

## Consequences

- **The rename touches every import in the workspace once.** That covers `Cargo.toml`,
  `deny.toml` and `fuzz/Cargo.toml`, and the crate lists of `scripts/check-client-platform.sh`,
  `scripts/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and
  `.github/workflows/release.yml`. It also covers `dependency_direction.rs`, and every ADR that
  names a moved path, through the map of the normalization.
- **The rustdoc of the five crates loses its citations.** Sentences that cite an ADR become `//`
  comments or go. A reader of the code still finds the record through the tests' `Verifies:`
  markers.
- **About fifty public signatures change to typed errors.** Each caller in a program maps the
  error to its own wording, as the programs already do for paths
  ([DEV-ten-crates-drivers-apart §17](DEV-ten-crates-drivers-apart.md)).
- **A release publishes every library at the application's version**, even when it did not
  change. A breaking change of a library rides a minor version of the application while it is
  below 1.0.
- **Q-1 to Q-3 are unchanged.** The same code compiles under new names, with the same features and
  dependencies. `thiserror` is a new direct dependency of the libraries.
- **Follow-ups, by topic:**
  - the restatement of the crate record;
  - the quality goal;
  - the rename;
  - the neutral surface and typed errors of the five libraries;
  - removing the duplicates found above;
  - the dissolution of `fleet-util`;
  - an ADR on the layering inside the application crates;
  - one ticket per later library.

## Enforcement

Tests in `crates/fleet-core/tests/dependency_direction.rs` will cite this ADR:
- **The list of libraries.** Every crate of the workspace is either a library of clause 1, named
  `hivevm-*` with `publish = true`, or one of `fleet-core`, `fleet-server`, `fleet-agent` and
  `fleet-tools` with `publish = false` (clauses 1, 3).
- **The direction.** No library names a `fleet-` crate, and the edges among libraries are clause
  8's (clause 8).
- **The neutral surface.** No line of a library's `src/` or `README.md` names `opamp-fleet`, an ADR
  identifier, or a link into `docs/`. No doc comment names `server.toml` or `supervisor.toml`
  (clause 4).
- **The error types.** No `pub fn` of a library returns `Result<_, String>` or
  `Box<dyn Error>`, and no library has a `pub use` of a dependency's crate (clauses 5, 6).
- **The versions.** Every library but `hivevm-opamp` takes `version.workspace = true` (clause 7).

**Not mechanically decidable:**
- whether a library holds one concern (clause 2);
- whether a doc comment uses Server, Client or Gateway as this project's roles (clause 4).

A test cannot tell a concern or a role from a word, so review judges both.
