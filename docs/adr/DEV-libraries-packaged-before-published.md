# DEV-libraries-packaged-before-published: The general libraries, the OpAMP libraries, the fleet contract, the Client and the highly available Server are projects of their own, a Client carries the contract crate `fleet-protocol` only where its manifest says so, and each library is packaged before the maintainer publishes it by hand

- **Status:** 🟢 accepted
- **Date:** 2027-01-01
- **Deciders:** Markus Brigl
- **Applies to:** Cargo.toml, every library crate with its manifest, public interface, rustdoc and error types (`crates/hivevm-opamp/` with its `LICENSE`, `NOTICE` and `README.md`, `crates/hivevm-opamp-connect/`, `crates/hivevm-transport/`, `crates/hivevm-tls/`, `crates/hivevm-pki/`, `crates/hivevm-nofollow/`, `crates/hivevm-archive/`), `crates/fleet-protocol/`, `crates/hivevm-release/`, `crates/fleet-agent/` with its Plugin port `src/supervisor/port.rs`, its registry `src/supervisor/mod.rs` and its `src/main.rs`, `crates/fleet-server/`, `crates/fleet-server-ha/`, crates/fleet-tools/ and the `[dependencies]` of `crates/fleet-tools/Cargo.toml`, the crate lists of `scripts/check-client-platform.sh`, `.github/scripts/check-build-hardening.sh` and `.github/workflows/release.yml`, the link checks of `hivevm-pki` in `scripts/check-rust.sh`, the dependencies of `fuzz/Cargo.toml`, the crate rules in `crates/fleet-protocol/tests/dependency_direction.rs`, the check that packages the libraries, `scripts/check-libraries-package.sh`, the mapping of a library's error in `crates/fleet-agent/src/error.rs`, `crates/fleet-server/src/trust/error.rs` and `crates/fleet-tools/src/error.rs`, every path, body, text or file format that two of the Client, a Server and the operator tool read alike, every new library crate, every new crate, module placement or dependency, every `pub use` of a library's item or of a dependency's crate in a library, and every `cargo publish` of a library
- **Supersedes:** [DEV-client-server-own-repositories](DEV-client-server-own-repositories.md)
- **Role:** toolchain

## Context

**Why this record restates the one before it.**
[DEV-client-server-own-repositories](DEV-client-server-own-repositories.md) decided the split on
2026-12-30. This record keeps its decision and its clause numbers, so a citation `§n` keeps its
meaning. Four things changed since:

- **Steps 1 and 2 of clause 17 are done.** Step 1 brought `hivevm-release` and `fleet-protocol`,
  with the fixed examples, in #386 to #396. Step 2 moved the generic items of `fleet-core` to the
  `hivevm-` libraries and deleted `crates/fleet-core` in #401. The structural tests run from
  `crates/fleet-protocol/tests/` since.
- **Step 3 said only that the libraries go to the registry.** It named no registry, no way to
  publish and no check before the publish.
- **Clause 9 named two libraries that open a file, and its next bullets let two more do so.** A
  reader who stopped at the first bullet held `pkcs11` of `hivevm-pki` and `build` of
  `hivevm-release` to be forbidden.
- **The *Context* misstated what a Client does with floors it cannot read.** The bullet below is
  corrected against the code.

**What the human asked for on 2026-12-30.** The Client and the Server shall be separable into
projects of their own. The human gave two reasons:

- **Clients are developed independently.** A client builder shall come, like the OpenTelemetry
  Collector Builder. With it, anyone builds a custom Client without changing this project.
- **The Server here is a simple reference implementation.** The complexity and the high
  availability become a project of their own.

What the ends say to each other for a package update and a self-update must stay shared. The human
settled four more points in the same conversation:

- The first goal is to separate the Client and the highly available Server.
- The libraries are told apart into general ones and ones for OpAMP.
- The builder decides whether a Client speaks OpAMP alone, for any OpAMP server, or the fleet's
  contract as well, for this project's Servers.
- A Client without `fleet-protocol` takes no package updates.

This serves G-8, a new process type as a new Plugin, and Q-8, building blocks as libraries of their
own.

**What the code showed on 2026-12-30, at `62d5497`.**

- **The programs are separate already, the tests are not.** `fleet-agent` and `fleet-server` do not
  name each other in `[dependencies]`. Twenty test files of `fleet-agent`, about 15 900 lines, run
  the real Server in the same process.
- **The contract is defined twice in places.**
  - The two paths of the package floors stand in both ends. The Client has types for their bodies,
    and the Server writes the JSON by hand.
  - The download route stands in the Server and in the Client's Gateway.
  - The form `ofe1.<id>.<secret>` of an enrolment token is checked by each end in code of its own.
  - The signing file's format stands in the operator tool and in the Server's bundled UI.
- **A reader refuses what it does not know.** The Client read the floors with
  `deny_unknown_fields`. One more field from a newer Server made every older Client fail to read
  them. `FloorFile::update` then logged a warning and decided the offers by the floors it held, as
  [PKG-versions-high-water-mark-floor §17](PKG-versions-high-water-mark-floor.md) asks for a failed
  fetch. So a raised floor silently failed to reach such a Client. Only a kept file that cannot be
  read refuses every offer. [SEC-post-quantum-hybrid](SEC-post-quantum-hybrid.md) had to add a
  second route for this reason. With releases that no longer move together, this becomes the
  ordinary case. Since step 1, the Client reads the served floors through `fleet_protocol::floors`,
  which ignores a field it does not know (clause 15).
- **The Plugin port is nearly free of the Client.** `supervisor/port.rs` names one function of
  `fleet-core` and one type of `hivevm-archive`. The list of the Plugins is a private function of
  `fleet-agent`, so a Plugin outside the crate cannot enter it.
- **The version is the workspace's.** The build script of `fleet-core` bakes it in. A Client built
  elsewhere would state the version of this project.
- **`fleet-core` holds what several programs use,** whether they have to agree on it or not. The
  package statements stand there beside a rate limit and a PKCS#11 adapter.
- **The simple Server is not small.** `fleet-server` has about 70 000 lines with its unit tests. It
  asks at more than twenty places whether its store is shared, for the sake of `fleet-server-ha`.
- **OpAMP alone carries a report and a configuration.** The interop job runs `opamp-go`'s client
  against the Server and the Client against `opamp-go`'s server
  ([API-protocol-held-by-two-oracles](API-protocol-held-by-two-oracles.md)). The schema leaves the
  method of a package signature to the Agent, so the package statements are this project's own.
- **A Client needs part of `fleet-core` without the contract.** The version grammar, the platform
  names, the password file and the audit chain serve a Client of any OpAMP server too.
- **Changes cross the cut.** About a third of the commits that touched `crates/` since 2026-12-13
  touched more than one of the Client, the Servers, the shared crates and the tool. This is the
  price of separate repositories. It falls as the contract settles.

**What the concept [Plugin](../../.agents/skills/propose-adr/concepts/plugin.md) says about it.** It
fits where others extend the system without changing it, and where variants ship from one code base.
It does not fit an extension interface nobody can describe yet. Here two Plugins implement the port,
and [CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md) describes it.

**What step 3 needs, as the tree showed on 2027-01-01.**

- **Cargo looks a library's dependencies up on a registry when it packages the library.** Packaged
  alone, `hivevm-tls` fails, since `hivevm-pki` is on no registry yet. Packaged in one run with
  `hivevm-pki`, it packages and builds. Cargo then resolves a dependency on a library of the same
  run against that library's package.
- **The libraries package today.** The nine crates that set `publish = true` packaged in one run
  with cargo 1.100.1, and each built from its package outside the checkout. Nothing in CI does so
  yet, although the *Enforcement* of the record this one restates named such a run.
- **Each library's manifest carries what a registry asks for:** a description, a licence, a
  repository, a `readme` and the files it includes.
- **The registry is not chosen.** The maintainer chooses it, and has not yet.
- **A publish takes the registry's token.** In CI, the token would be a secret the project holds.

**What stays from the records before.** The clauses 1 to 17 stand here under the same numbers.
Clause 1 says who runs the first publish, clause 9 names the four libraries that open a file in
one list, and clause 17 records steps 1 and 2 as done and cuts step 3 in two. Clause 10 keeps its
map as the record of where the items of `fleet-core` went.
[DEV-client-server-own-repositories](DEV-client-server-own-repositories.md) restated the cut of the
workspace by concern that [DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md) decided, with
`fleet-core` gone and the new crates in. Two judgements turned then. The rule of an ending
certificate became generic and went to `hivevm-pki`, while what `pki status` prints and exits with
stayed this project's. The version grammar and the platform table became generic too and went to
`hivevm-release`.

## Decision

We will split the workspace into five projects, whose Client and Servers share OpAMP and the
optional contract crate `fleet-protocol` alone.

1. **The libraries are publishable, and each project has its own version.**
   - The libraries are:
     - the `hivevm-` crates of clause 2, which another project uses as they stand;
     - `fleet-protocol`, `fleet-client-plugin-api` and `fleet-client-core`, which a custom Client
       or a Server builds on.
   - Each library sets `publish = true`. Every other crate sets `publish = false`.
   - A crate carries the version of the workspace it stands in, with two exceptions:
     - The `MAJOR.MINOR` of `hivevm-opamp` is the Baseline's, and its patch number is its own. A
       breaking change waits for the next Baseline. Before its first `cargo publish`, a breaking
       change lands at the version it has.
     - `fleet-protocol` has a semantic version of its own, from `0.1.0` on.
   - `hivevm-opamp` carries its metadata and opamp-spec's licence beside the schema.
   - Each library's manifest must carry a description, a licence, a repository, and a `readme`
     where the library has a `README.md`.
   - The maintainer runs the first `cargo publish` of each library by hand (clause 17, part 3b).
     No crate leaves this repository before the libraries it names are on the registry.
   - Another repository names a crate that is not on the registry by a git tag. Its tests name a
     Server, a Client or `fleet-conformance` so.
   - A library goes to the registry after every library it names.
   - `fleet-client-builder` is released as a program, as `opamp-fleetctl` is.
   - Clauses 3, 9 and 11 bind the `hivevm-` libraries. Clause 11 also binds the two crates it names.

2. **The crates stand in five repositories.** Each repository is one workspace with one lockfile and
   one pinned toolchain.
   - `hivevm-commons` holds the general libraries, which know neither OpAMP nor this project:
     - `hivevm-transport`, the listener, the connect and the token buckets a sender is counted in;
     - `hivevm-tls`, TLS from material the program hands it;
     - `hivevm-pki`, keys, requests and certificates, and what a program does on a PKCS#11 token;
     - `hivevm-nofollow`, the files, a password file included;
     - `hivevm-archive`, the archives;
     - `hivevm-release`, what names a build of a program: its version and its platform.
   - `hivevm-opamp` holds the libraries for any OpAMP project:
     - `hivevm-opamp`, the OpAMP protocol without input or output;
     - `hivevm-opamp-connect`, the protocol's drivers.
   - `opamp-fleet`, this repository, holds the contract and what stands beside both ends:
     - `fleet-protocol`, the contract of clause 12;
     - `fleet-tools`, the operator tool of clause 6;
     - `fleet-server`, the reference Server of clause 14;
     - `fleet-conformance`, the tests of clause 16.
   - `opamp-fleet-client` holds the Client of clause 13:
     - `fleet-client-core`, the Client as a library, today's `fleet-agent`;
     - `fleet-client-plugin-api`, the port a Plugin is written against;
     - `fleet-client-builder`, the program that builds a Client from a manifest;
     - `fleet-client`, the Client this project releases.
   - `opamp-fleet-server-ha` holds the full Server of clause 14:
     - `fleet-server-ha-core`, today's `fleet-server`;
     - `fleet-server-ha`, the shared stores and the instances.

   A library's directory is `crates/<name>`, and its Rust name is the name with underscores.
   `[workspace.dependencies]` pins each version once. `rust-toolchain.toml` pins the compiler. A
   further crate needs a concrete need a module cannot meet: compile time, reuse, or a dependency
   boundary. Hexagonal seams live as modules first.

3. **A `hivevm-` library holds one concern, and an item enters by what it does.** Who uses an item
   never decides its crate.
   - What the Baseline defines goes to `hivevm-opamp` or `hivevm-opamp-connect` (clause 4).
   - What clause 7,
     [DEV-communication-libraries-count-senders §10](DEV-communication-libraries-count-senders.md)
     and
     [DEV-communication-libraries-count-senders §11](DEV-communication-libraries-count-senders.md)
     name goes to `hivevm-pki`, `hivevm-tls` or `hivevm-transport`.
   - What two programs must agree on goes to `fleet-protocol` (clause 12).
   - A generic item goes to a `hivevm-` library.
   - Any other item stays in its program, even where a second program has one like it.
   - A generic item that a program holds stays there until a change takes it out. That change names
     a library of the form of clause 2, in a ticket that cites this clause. The surveyed candidates
     are the blob store, the OS service and the process runner. None of them is decided here.

   Nothing enters to make a crate look less small. Review judges each addition by what it costs the
   crates that link it.

4. **What goes where.**
   - `hivevm-opamp`, always:
     - `proto` and `frame`, the generated types and the WebSocket framing
       ([API-protocol-held-by-two-oracles](API-protocol-held-by-two-oracles.md));
     - `uid`, the `instance_uid` type;
     - `attributes`, constants for the attribute keys of the semantic conventions:
       - the keys this project matches on: `SERVICE_NAME`, `SERVICE_INSTANCE_NAME`,
         `SERVICE_NAMESPACE`, `SERVICE_VERSION`, `OS_TYPE`, `OS_DESCRIPTION` and `HOST_ARCH`;
       - `SERVICE_PREFIX` and `SERVICE_INSTANCE_ID`;
       - the keys the Client writes of its host: `OS_NAME`, `OS_VERSION`, `OS_BUILD_ID`,
         `HOST_NAME`, `HOST_ID`, `HOST_CPU_MODEL_NAME`, `HOST_IP` and `HOST_MAC`;
       - the accessors over them; `string_value` states once that an empty string is not a value;
     - `endpoint`, with `OPAMP_PATH` (`/v1/opamp`), `PROTOBUF_CONTENT_TYPE`, `is_protobuf`, and
       `decode_body`. `decode_body` applies the Baseline's gzip MUST and enforces the size limit
       *after* decompression. Its `BodyError` separates unsupported encoding, undecodable gzip and
       too large;
     - `client::protocol`, an Agent's protocol state machine, with `Session`, `ReportSink`,
       `StopSignal`, `AfterReply` and `Ended`;
     - `server::protocol`, the sequence of a report, the merge of available components and the
       replies a refusal and a bad request take;
     - what a refusal and its `Retry-After` mean to a session.
   - `hivevm-opamp-connect`, behind its features:
     - the server endpoint with its WebSocket upgrade, `Handler` and the types around it;
     - an Agent's connection, the two transports' drivers and the probe;
     - the framing of a WebSocket connection, by `hivevm-opamp`'s `frame`.
   - `hivevm-tls`, `hivevm-pki` and `hivevm-transport`: what clause 7,
     [DEV-communication-libraries-count-senders §10](DEV-communication-libraries-count-senders.md)
     and
     [DEV-communication-libraries-count-senders §11](DEV-communication-libraries-count-senders.md)
     name. The path-based wrappers of their readers and the error wording stay in each end, where
     what the file means is known.
   - `hivevm-pki`, behind its `ending` feature: the rule that says when a certificate is ending,
     with the reading of a certificate's end. The program hands it the days of the warning
     ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).
   - `hivevm-pki`, behind its `pkcs12` feature: the PKCS#12 codec, `seal` and `open` over bytes, and
     the PEM writer `pem_block`, which writes one PEM block in a buffer wiped on drop
     ([SEC-client-secrets-kept-close](SEC-client-secrets-kept-close.md)).
   - `hivevm-pki`, behind its `pkcs11` feature: what the full Server's token adapter and the
     operator tool alike do on a PKCS#11 token
     ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
   - `hivevm-transport` also holds `rate`, the token buckets a Server and a Gateway count a sender
     in ([SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md)).
   - `hivevm-nofollow`:
     - `nofollow`, the file operations that follow no link
       ([CLT-service-accounts-sysusers-network](CLT-service-accounts-sysusers-network.md));
     - `password`, which reads the first line of a password file.
   - `hivevm-release`:
     - `version`, the version grammar and its ordering;
     - `platform`, the spellings of an operating system and an architecture;
     - behind its `build` feature, what a program's build script stamps its version with
       ([OPS-each-program-stamps-its-version §4](OPS-each-program-stamps-its-version.md)).
   - `hivevm-archive`:
     - `archive`, the unpackers of a package's artifact and the 7z Unix-mode convention, by which
       the Client installs
       ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
     - `tree`, the links a kind's tree package keeps, which the Client creates
       ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
     - behind its `pack` feature, the packers of the same formats, from
       `crates/fleet-tools/src/package.rs`. Only the operator tool turns on `pack`.

5. **What exists once stays in its end.**
   - These items stay in a Server:
     - its router and admission;
     - its CA, whose use cases issue through `hivevm-pki`;
     - its `attr_map`, a decision about the REST view.
   - These items stay in the Client:
     - its CSR flow and the persistence of its connection settings;
     - the staging, the proof, the probation and the rollback of an update.
   - The link of an audit record's hash chain stands in the Client and in the full Server, in code
     of its own each. The two records never meet
     ([SEC-audit-records-chained](SEC-audit-records-chained.md)).
   - Each end chooses which TLS and credential material it hands `hivevm-opamp-connect`,
     `hivevm-transport` and `hivevm-tls`.

   A later measurement that finds one written twice moves it under clause 3.

6. **The operator tool is its own crate, depending on neither end.** `crates/fleet-tools` produces
   `opamp-fleetctl` ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)) and has no
   library.
   - Its `[dependencies]` must not name a crate of the Client or of a Server, in any target table.
   - Its `[dependencies]` must not name `hivevm-opamp` or `hivevm-opamp-connect`. The tool speaks no
     OpAMP.
   - It uses `hivevm-tls`, `hivevm-pki`, `hivevm-transport` with its `response` feature alone,
     `hivevm-nofollow`, `hivevm-archive` with `pack`, `hivevm-release` and `fleet-protocol`, rather
     than restating them.
   - It reads the operator's PKCS#12 file and its password file by the rules the Client uses for its
     own.
   - Its `[dev-dependencies]` may name a Server. Its integration tests may run the real Server on
     what the tool wrote.
   - Once the Client has left this repository, the tests that run the real Client on what the tool
     wrote stand in `opamp-fleet-client`. They run the released `opamp-fleetctl` at a pinned
     version.
   - Nothing depends on `fleet-tools`.

   The tool-only dependencies, such as the 7z writer and the release listing, are `fleet-tools`'
   own. One may also stand behind a feature only the tool turns on, as `hivevm-archive`'s `pack`.
   The code that makes the fleet's certificate authorities lives in `fleet-tools` too. No end runs
   it.

7. **`hivevm-pki` holds keys, certificate requests and certificates.**
   - Without a feature, it holds:
     - the rules of a serial and a name: `name_hash`, `normalize_serial` and the 20-octet bound;
     - `read`, the reading of a certificate, its issuer and serial, `verify` of a signature, and
       `Ca` with `issued`;
     - `key`, a host or CA key of either kind, with its PEM, public key, fingerprint and signature;
     - `csr`, the strict decode of a request and the reading of a URI it requests.
   - In every build, `ml_dsa` holds:
     - the ML-DSA-65 key and its system-random adapter;
     - the reading and building of a request, and `verify`;
     - the subject and SAN types its `Authority` and `Leaf` take;
     - the answer whether the build carries ML-DSA-65.
   - Only the code that links `ml-dsa` and
     `x509-cert` stands behind `post-quantum`; without it each ML-DSA-65 operation fails
     ([SEC-post-quantum-hybrid §4](SEC-post-quantum-hybrid.md)).
   - Behind `issue`, it holds what signs a certificate:
     - `issue`, with the random serial, the clock skew, the leaf by its role and the authority built
       from a CA's certificate and key;
     - the ML-DSA-65 `Authority` and `Leaf`, which sign only where `post-quantum` is on as well.
   - A program reads its key file itself (clause 9).
   - Behind `pkcs12`, it holds the PKCS#12 codec and `pem_block` (clause 4).
   - Behind `ending`, it holds the ending rule and the reading of a certificate's end (clause 4).
   - Behind `pkcs11`, it holds the token adapter of clause 4.
   - A Server that signs and the operator tool turn on `issue`.
   - The Client must not turn on `issue` or `pkcs11` in a normal dependency table. Its tests may.
   - A default build of `hivevm-pki` carries no ML-DSA code.

8. **The crates depend in one direction, and no end depends on the other.** A test decides each
   rule. The rules speak of the crates of the five projects, not of a third party's.
   - No `hivevm-` library names a `fleet-` crate.
   - `hivevm-pki`, `hivevm-opamp`, `hivevm-nofollow`, `hivevm-archive` and `hivevm-release` name no
     crate of the five projects.
   - `hivevm-tls` names none but `hivevm-pki`. It names that one only behind `post-quantum`.
   - `hivevm-transport` names none but `hivevm-tls`.
   - `hivevm-opamp-connect` names none but `hivevm-opamp`, `hivevm-tls` and `hivevm-transport`.
   - `fleet-protocol` names none but `hivevm-pki` and `hivevm-release`.
   - `fleet-client-plugin-api` names none but `hivevm-release` and `hivevm-archive`.
   - `fleet-client-core` may name every library, and no other crate. It names `fleet-protocol` only
     behind its feature `fleet`.
   - `fleet-client` names `fleet-client-core` and its Plugins alone.
   - `fleet-client-builder` names no crate but `fleet-protocol`.
   - `fleet-conformance` names none but `fleet-protocol` and the `hivevm-` libraries.
   - No crate of the Client names a crate of a Server in `[dependencies]`, and no crate of a Server
     names one of the Client's there.
   - The `[dev-dependencies]` of the Client may name a Server. Those of the full Server may name the
     Client.
   - The full Server and the reference Server do not name each other.
   - A crate that produces a program may also name `hivevm-release` under `[build-dependencies]`,
     whatever its rule above says.
   - Every crate names an item of a `hivevm-` library by the library's own path. No crate re-exports
     one.
   - No library has a `pub use` of a dependency's crate. A dependency's type in a signature is part
     of the interface and stays.

9. **A `hivevm-` library names nothing of this project.** This holds for its shipped code, its
   rustdoc, its `README.md` and its error messages. None of them names:
   - the product or a `urn:opamp-fleet:` URI;
   - a configuration file or key of this project;
   - the roles Server, Client, Gateway or Supervisor as this project's;
   - an ADR identifier, or a link into `docs/`.

   Why a library chose something stays in `//` comments and in its tests, whose `Verifies:` markers
   cite the record.
   - A `hivevm-` library reads no configuration format and depends on no crate of the five
     projects but other `hivevm-` libraries (clause 8).
   - A `hivevm-` library opens no file, but for four:
     - `hivevm-nofollow` and `hivevm-archive`, whose concern is files;
     - `hivevm-pki`, which loads the PKCS#11 module a program names, behind `pkcs11` alone;
     - `hivevm-release`, which reads a git repository, behind `build` alone.
   - A crate may turn on `build` of `hivevm-release` only under `[build-dependencies]`.
   - `hivevm-transport` names no item of `hivevm-opamp` or `hivevm-opamp-connect`. What a status, a
     message or a heartbeat means to OpAMP stays in `hivevm-opamp` or `hivevm-opamp-connect`.
   - What a certificate means to this project stands in `fleet-protocol`: the host URI and its
     reading, the proofs and the naming.

10. **An ADR that names a moved path governs the code at its new path.** Until a normalization
    restates the record, this map holds for every ADR in force. A session that touches a new path
    must read the ADRs that bind the old path. The binding sensor matches paths alone. The rows of
    `fleet_core` and `crates/fleet-core/` record where the items of the deleted crate went in steps
    1 and 2 of clause 17. The other rows bind from the step that moves their path.

    | Old | New |
    |---|---|
    | `fleet_core::version`, but for `current`, and `fleet_core::platform` | `hivevm_release`, under the same names |
    | `fleet_core::version::current` and `crates/fleet-core/build.rs` | each program, and `hivevm_release` behind `build` for what the build script does ([OPS-each-program-stamps-its-version §4](OPS-each-program-stamps-its-version.md)) |
    | `fleet_core::package` but for its range items, `attributes`, `host`, `csr`, `renewal`, `bootstrap_proof`, `revocation_list`, `naming`, `pkcs12` and `identity` | `fleet_protocol`, under the same names |
    | `fleet_core::ending` | `hivevm_pki::ending`, and `fleet_protocol::pki_status` for what a program prints |
    | `fleet_core::rate` | `hivevm_transport::rate` |
    | `fleet_core::pkcs11` | `hivevm_pki::pkcs11` |
    | `fleet_core::password` | `hivevm_nofollow::password` |
    | the range items of `fleet_core::package` | `fleet_protocol::download` |
    | `fleet_core::audit_chain` | the Client and the full Server, each its own |
    | `fleet_core::error` | each program |
    | `crates/fleet-core/tests/` | `crates/fleet-protocol/tests/`, or the tests of the library an item went to |
    | `crates/fleet-agent/src/supervisor/port.rs` | `fleet-client-plugin-api` |
    | the rest of `crates/fleet-agent/` | `fleet-client-core`, and `fleet-client` for the binary |
    | `crates/fleet-server/` | `fleet-server-ha-core` |

    From step 8 of clause 17 on, the last row does not bind the reference Server, which then stands
    at the old path.

11. **A library's errors are its own types, and each cause stands once.** Every public function of a
    `hivevm-` library that can fail returns an error type of that library. No public signature
    returns `String` or `Box<dyn Error>` as its error.
    - The error type a public function returns is an enum that derives `thiserror::Error`, one per
      crate or per module.
    - Two libraries write their error types by hand instead. `hivevm-opamp` depends on `prost`,
      `uuid` and `flate2` alone
      ([DEV-communication-libraries-count-senders §1](DEV-communication-libraries-count-senders.md)).
      A default build of `hivevm-transport` has no dependency, so
      `hivevm_transport::loopback::UrlError` is written by hand
      ([DEV-communication-libraries-count-senders §11](DEV-communication-libraries-count-senders.md)).
    - A variant carries a dependency's error as its `source()`. Its message must not print that
      cause.
    - A variant with no words of its own is `#[error(transparent)]`.
    - Each program maps a library's error to its own wording where it handles the error. It must
      append the causes the library leaves to `source()`.
    - The function `with_causes` in the `error` module of each program appends them.
    - This clause holds for `fleet-protocol` and `fleet-client-plugin-api` too.

12. **`fleet-protocol` is the contract of this project beside OpAMP.** It changes nothing the
    Baseline defines. It holds what two of the Client, a Server and the operator tool must read
    alike and the Baseline does not define.
    - It holds:
      - `package`, the statements a package signature and a floor signature cover, and the check of
        a signature pair;
      - `download`, the route of an artifact, built and parsed, and the range it is served in;
      - `floors`, the two paths and the bodies of the package floors;
      - `signing_file`, the formats `opamp-fleet-signing-v1` and `opamp-fleet-signing-v2`;
      - `attributes`, this project's own attribute keys and the Client's Agent type;
      - `enrolment_token`, the form `ofe1.<id>.<secret>`;
      - `host`, `csr`, `renewal` and `bootstrap_proof`, the URI that names a certificate's host and
        the proofs a request carries;
      - `pkcs12` and `identity`, the bootstrap file and its opening;
      - `naming`, what a certificate is called;
      - `pki_status`, the days of the warning, the line and the exit code of `pki status`;
      - `revocation_list`, the path and the body of the list a Gateway reads.
    - An Agent that only reports and takes a configuration needs none of it. A Server must serve
      such an Agent by the Baseline and its client certificate alone.
    - It must not open a file, open a connection, spawn a task or read a clock.
    - It must not name `tokio` or `axum`.
    - It holds no step of an update. How an update is installed is the Client's, and who is offered
      one is a Server's.
    - A package update and a self-update use the same items of it. Only the Agent type of the
      Package tells them apart.
    - A value and its reader are two modules, so a core module of the Client may name the value
      ([DEV-ports-and-adapters](DEV-ports-and-adapters.md)).
    - Neither end may define an item of this list a second time. A test compares each of the
      two exceptions with `fleet-protocol`:
      - a Server's bundled UI states the signing formats in JavaScript;
      - `fleet-client-core` states the Agent type of the Client and the prefix `supervisor.`.

13. **A Client is built from a manifest.**
    - `fleet-client-plugin-api` holds the port of
      [CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md). A Plugin outside
      this project must need no other crate of the Client.
    - `fleet-client-core` holds the whole Client but its list of wrapped Plugins, its product and
      its version. It offers one entry point, which takes the three.
    - The manifest names:
      - the product and its version;
      - the version of `fleet-client-core`;
      - each Plugin with its version;
      - the servers the Client is for, `opamp` or `fleet`.
    - `fleet-client-builder` reads the manifest, writes a Cargo project from it and builds that
      project.
    - A Client for `opamp` speaks the Baseline through `hivevm-opamp-connect` and carries no code of
      `fleet-protocol`:
      - It takes no package, for a Managed Process or for itself, and must not declare
        `AcceptsPackages`.
      - It has no floors, no enrolment by a bootstrap certificate or a token, and no Gateway Mode.
      - It renews its client certificate by the Baseline's CSR flow, without a proof of clause 12.
      - It reports the Agent type `supervisor` and no `supervisor.*` key. It refuses such a key in
        `[attributes]`, as every Client does.
      - Who runs it updates it from outside, such as by a package manager.
    - A Client for `fleet` is the same with the feature `fleet` of `fleet-client-core` turned on. It
      speaks the Baseline and the whole contract.
    - No setting of a host turns the contract on or off. Another choice is another build.
    - A manifest must hold no credential and no address of a server. Both stay in `supervisor.toml`.
    - `fleet-client` is the Client this project releases. It is for `fleet`. From step 7 of clause
      17 on, the tree holds its manifest and its lockfile, and no source of it. Only the builder
      builds it.
    - The builder must build from the lockfile beside a manifest, where one stands there. It must
      fail where the lockfile does not fit the manifest.
    - A Client states the version of its manifest, not that of `fleet-client-core`.
    - A Plugin is compiled in. It runs with the rights of the Client, and nothing confines it. Who
      builds a Client answers for the Plugins the manifest names.

14. **The reference Server is small, and the full Server stands apart from it.**
    - `fleet-server` shows every part of the contract of clause 12 and of the Baseline a Client
      needs. It keeps its state on files.
    - It must hold no code for a shared store, a lease or a second instance.
    - It is written on `hivevm-opamp-connect` and `fleet-protocol`. It is not cut out of the full
      Server.
    - Today's `fleet-server` moves to `opamp-fleet-server-ha` whole, as `fleet-server-ha-core`, with
      its behaviour unchanged. The full Server serves a data directory alone as well.
    - This repository must not stop releasing the full Server before the full Server is released
      from its own.
    - From then until the reference Server comes, this repository holds no Server. Its tests run the
      full Server at a pinned version.

15. **The contract changes so that ends of different releases still meet.**
    - A reader of a body that carries no signature over the body itself must ignore a field it does
      not know. The floors, as a Server serves them, are such a body.
    - A file an end keeps for itself is no part of the contract, and this clause does not bind it.
    - A reader of a signing file must refuse a field and a format it does not know.
    - A writer must not give an existing field another meaning.
    - A change an older reader cannot read takes a new path or a new format identifier. The old one
      is served beside it as long as a supported release reads it.
    - A signed statement never changes. A new statement takes a new prefix.

16. **`fleet-conformance` holds both ends to the contract.**
    - It holds fixed examples of every signed statement, body, token, file and proof of clause 12.
      Each example is a file that a program in another language is able to read.
    - The examples come with `fleet-protocol` and move to `fleet-conformance` once that crate
      stands.
    - It holds a suite that runs against a Server over the network and names no crate of a Server.
    - `fleet-server` and the full Server must pass the same suite.
    - A Client for `fleet` must pass the examples and run its end-to-end tests against a Server of
      this project.
    - A Client for `opamp` must run its end-to-end tests against `opamp-go`'s server
      ([API-protocol-held-by-two-oracles](API-protocol-held-by-two-oracles.md)).
    - A release of the Client is tested against the last release of each Server.
    - A release of a Server is tested against the last release of the Client.
    - Each repository pins the release of the other end it tests against. A change of both ends is
      released in one repository first and then taken up in the other.

17. **The split goes in steps, and a step waits for what it contradicts.** Each step leaves every
    check green.
    1. Done: `hivevm-release` came, and `fleet-protocol` came with the fixed examples (#386 to
       #396).
    2. Done: the generic items went to the `hivevm-` libraries, `pki_status` followed
       `hivevm_pki::ending`, and `crates/fleet-core` was deleted (#401).
    3. The `hivevm-` libraries and `fleet-protocol` go to the registry, in two parts:
       - **3a, the probe.** CI packages every library, that is every crate that sets
         `publish = true`, as a registry receives it.
         - The check packages all libraries in one run, so a library that names another is
           packaged against that library's package of the same run.
         - The check builds each library from its package, outside the checkout.
         - The check fails on a library that does not package or does not build from its package.
         - CI runs the check, and the local gate does not: it needs the registry's index.
       - **3b, the first `cargo publish`.** The maintainer runs it for each library by hand, from a
         local checkout.
         - The maintainer runs it only at a commit at which the probe passed.
         - The maintainer runs it for the libraries in the order of their dependencies (clause 1).
         - No registry token may stand in the repository, in CI, or in a log.
       - The first `cargo publish` of a library takes the version clause 1 gives it.
       - Part 3b waits for the maintainer's choice of the registry. Until then, step 3 pauses after
         part 3a.
    4. `fleet-agent` moves to `opamp-fleet-client`, with its name and its behaviour unchanged.
    5. `fleet-server` and `fleet-server-ha` move to `opamp-fleet-server-ha` with their behaviour
       unchanged, the first as `fleet-server-ha-core`.
    6. `fleet-agent` becomes `fleet-client-core` with its feature `fleet`, and
       `fleet-client-plugin-api` and `fleet-client` come.
    7. `fleet-client-builder` comes, builds `fleet-client`, and builds a Client for `opamp`.
    8. `fleet-conformance` and the reference Server come, and both Servers pass the suite.
    9. The general libraries move to `hivevm-commons`, and the OpAMP libraries to `hivevm-opamp`.

    - Part 3b waits for part 3a.
    - Steps 4 and 5 wait for step 3, part 3b included, and neither waits for the other. With both,
      the Client and the highly available Server are separate, and work may stop there.
    - Step 6 waits for step 4, step 7 for step 6, and step 8 for step 5.
    - Step 9 waits for steps 4 and 5. Until it, the libraries stand in this repository.
    - A crate must move together with the structural tests that bind it. Each repository runs them
      on its own crates.
    - Until its step is done, a crate keeps its place, its name and its dependencies.
    - A step must not start while an ADR in force or the specification says otherwise. The ADR
      that supersedes it, or the human's change of the specification, comes first. The
      *Consequences* name them.

**Out of scope:**

- the package identity of a custom Client for `fleet`, that is whether it has an Agent type of its
  own;
- the credential a Client for `opamp` sends beside a client certificate, such as a token;
- the name of the reference Server's program;
- how many older releases an end supports;
- the format of the manifest, and the installers of a custom Client;
- which functions the reference Server has beyond clause 14;
- a Plugin loaded at run time;
- the CSR flow and the Server's CA, which stay in the ends with
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md);
- the registry the libraries go to, which the maintainer chooses;
- the release routine of each repository, and how a library reaches the registry after its first
  `cargo publish`;
- the inner layering of the programs.

## Latitude

- The module and feature names inside `fleet-protocol`, and which of its modules stand behind a
  feature: no ADR.
- Whether `fleet-server-ha-core` and `fleet-server-ha` later become one crate: no ADR.
- The order of the items within a step: no ADR.
- Where the check of part 3a of clause 17 lives: no ADR.

## Alternatives considered

- **One repository, with a version and a release for each end.** It gives independent releases,
  keeps a change across the cut in one pull request, and was the first advice of 2026-12-30. The
  human's reasons go beyond releases: custom Clients come from outside, and the full Server is a
  project of its own.
- **Keep everything in one workspace, at one version.**
  [DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md) chose so while the interfaces moved.
  It stays the cheapest for a change across the ends. A custom Client would then need a fork of
  the whole.
- **Rename `fleet-core` to `fleet-protocol` and keep its content.** The smallest change. Every
  change of the rate limit or the PKCS#11 adapter would then be a new version of the contract, and
  every custom Client would carry both.
- **Keep a small `fleet-core` beside `fleet-protocol`.** It spares `hivevm-release`. The
  repositories would then share a second internal crate, to be versioned for all of them.
  [DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md) kept `fleet-core`, since its items
  would otherwise be written twice. Clause 10
  gives each item one home, but for the audit chain's link and `with_causes`, which are short.
- **A library each for the rate limit, the audit chain and the PKCS#11 adapter.** Each would hold
  one concern. Together they have about 540 lines with their tests, and each would need a release, a
  version pin and a licence of its own.
- **The version grammar and the platform names in `fleet-protocol`.** It spares `hivevm-release`. A
  Client for `opamp` and every Plugin would then link the contract.
- **A setting in `supervisor.toml` instead of two builds.** One program would serve every server.
  The released Client would then hold code this project's Servers never ask for, such as the sending
  of a token.
- **The check of a package signature in every Client.** A Client for `opamp` could then update
  itself where the server passes the signature on. It would carry a part of the contract, and
  `opamp` would no longer mean the Baseline alone. It may come later as a choice of its own in the
  manifest.
- **A crate for each kind of server.** It would let others write a kind of their own. Nobody asked
  for one, and a feature of `fleet-client-core` tells the two apart.
- **The contract in `hivevm-opamp-connect`.** That crate serves any OpAMP project and follows the
  Baseline. The contract is this project's, changes with it, and is read by the operator tool, which
  speaks no OpAMP.
- **Each end defines the contract for itself, held by the specification alone.** No shared crate at
  all. The floors, the route and the token show what comes of it: two definitions that nothing
  compares.
- **The full Server builds on the reference Server.** Less code stands twice. The reference Server
  would then carry the extension points of the full one, as `fleet-server` does today, and would not
  be simple.
- **A repository for each library.** Each would need its own CI, release and version pins, while
  most changes touch several. The general and the OpAMP libraries stand in one repository each, as
  they have different readers and follow different versions.
- **Shared libraries loaded at run time instead of a builder.**
  [CLT-plugins-act-through-the-core](CLT-plugins-act-through-the-core.md) rejected them, as Rust has
  no stable ABI.
- **WebAssembly Plugins instead of a builder.** They would be confined, and one Client would serve
  all. They need a runtime and a decision on trust. The port stays ready for them.
- **Cargo features of `fleet-agent` as the way to a custom Client.** They leave a Plugin out of a
  build. They do not bring one in from outside.
- **A template repository instead of a builder.** An author would copy a `main.rs` and keep it in
  step with the core by hand.
- **A CI workflow that publishes on a tag, with the registry's token as a secret.** Each release
  would reach the registry without a hand. The token would then be a secret the project holds, in
  the host's secrets and in reach of every workflow that runs on a tag. A first publish names a
  crate on a registry for good, and the maintainer wants to run it.
- **Trusted Publishing of crates.io, through the host's OpenID Connect token.** No long-lived token
  would stand anywhere. It binds the project to crates.io, a registry not yet chosen, and it still
  publishes from CI, which the maintainer wants to run by hand for the first publish.
- **Choose the registry now, crates.io or a private one.** Step 3 could then end. The choice is the
  maintainer's, and it is not made. The probe needs no registry, so it need not wait.
- **A version of its own, from `0.1.0`, for each `hivevm-` library.** Each library would then
  version by its own changes. Each release would then need a decision on each library's version.
  The human kept clause 1: the workspace's version, with `hivevm-opamp` and `fleet-protocol` on
  their own.
- **Package each library alone, or skip the build from its package.** A library that names another
  does not package alone before that library is on a registry. Without the build, a file that a
  library needs and its `include` leaves out would show only at the publish.
- **A restatement without step 3.** It would mend clause 9 and the *Context* alone. Step 3 would
  still say nothing about how the libraries reach a registry, and steps 4 and 5 wait for it.

## Sources / Prior art

- The human's requests and answers of 2026-12-30, and G-8, G-19, G-20 and Q-8 of
  [`docs/SPECIFICATION.md`](../SPECIFICATION.md).
- [DEV-client-server-own-repositories](DEV-client-server-own-repositories.md), the record this one
  restates, with its sources.
- [DEV-crates-cut-by-concern](DEV-crates-cut-by-concern.md), with the surveys and the sources of its
  clauses. Further alternatives to clauses 1 to 11 stand there.
- The tree at `7061c84a`: `crates/`, the manifests of the libraries, and
  `crates/fleet-agent/src/packages/floors.rs`, whose `FloorFile::update` corrects the *Context*.
- The tree at `62d5497`: the dependency tables of every manifest, the uses of `fleet_core` in each
  crate, and the history of `crates/` since 2026-12-13.
- The human's answers of 2027-01-01 on step 3: criteria and a probe now, the registry later, the
  first publish by the maintainer's hand, and the workspace's version for the `hivevm-` libraries.
- `cargo help package` and `cargo help publish` of cargo 1.100.1, read on 2027-01-01. With
  `--registry`, cargo writes the lockfile of interdependent crates packaged together "under the
  assumption that dependencies will be published to this registry". The reference they cite:
  <https://doc.rust-lang.org/cargo/reference/publishing.html>.
- A run of `cargo package` on 2027-01-01 at `7061c84a`. `hivevm-tls` alone failed with "no
  matching package named `hivevm-pki` found". The nine libraries together packaged and built.
- The OpenTelemetry Collector Builder, read on 2026-12-30: a manifest names the distribution and its
  modules, and `ocb` writes the sources and builds them.
  - <https://github.com/open-telemetry/opentelemetry-collector/blob/main/cmd/builder/README.md>
  - <https://opentelemetry.io/docs/collector/extend/ocb/>, read in its source repository
- The concept [Plugin](../../.agents/skills/propose-adr/concepts/plugin.md) and its source, Martin
  Fowler, *Patterns of Enterprise Application Architecture: Plugin*,
  <https://martinfowler.com/eaaCatalog/plugin.html>, as the concept cites it.
- The index of crates.io, queried on 2026-12-30: none of the names of the new crates of clause 2
  was registered. `fleet-server-ha-core` and `fleet-server-ha` are not published and were not
  queried.

## Consequences

- Positive: a Plugin and a custom Client need no change to this project and no fork of it (G-8).
- Positive: the contract stands once, in one small crate, and an end of another release or in
  another language has fixed examples to be tested against.
- Positive: whoever reads the reference Server meets no lease, no schema and no database.
- Positive: a project without OpAMP takes the general libraries alone, and an OpAMP project takes no
  code of this one (Q-8).
- Positive: a Client can be built for a server of another project, and the released Client holds no
  code for one.
- Positive: the first goal is reached after step 5, without the builder and the reference Server.
- Negative / trade-offs: a change of the contract needs a release of `fleet-protocol` and a pull
  request in each repository that takes it up. About a third of the recent commits would have been
  of this kind.
- Negative / trade-offs: the logic of a simple Server stands twice, in the reference and in the full
  one. A defect in it, a security defect included, has to be mended in both.
- Negative / trade-offs: an operator who uses more than the reference Server offers exchanges the
  program for the full one.
- Negative / trade-offs: a custom Client carries what its builder puts in. Q-5 asks that a Plugin
  reach a file, a process, the host or the network only through the core. A test holds this for the
  Plugins in the tree and cannot hold it for one from outside.
- Negative / trade-offs: a Client for `opamp` gets no update of its own or of its Managed Processes.
  The two kinds of Client also need tests each.
- Negative / trade-offs: the tests of the Client, of the full Server and of the operator tool name
  each other's programs across repositories. A change of both ends takes two releases.
- Negative / trade-offs: a change of `hivevm-pki` reaches a program through up to four releases. Two
  versions of it in one build have types that do not fit each other.
- Negative / trade-offs: the link of the audit chain stands twice, and a defect in it is mended
  twice.
- Negative / trade-offs: this repository holds no Server between steps 5 and 8.
- Negative / trade-offs: five repositories need five sets of checks and releases.
- Negative / trade-offs: step 3 stops after part 3a until the maintainer chooses the registry.
  Steps 4 and 5, and the first goal with them, wait as long.
- Negative / trade-offs: the first publish of each library is a hand's work, in a fixed order. A
  library published at a commit the probe did not pass is not caught by a check.
- Positive: a library that would not build from its package fails a check before any publish, and
  no registry token is a secret of the project.
- Follow-ups that a step waits for, by step:
  - **Steps 1 and 2, done:**
    [OPS-each-program-stamps-its-version](OPS-each-program-stamps-its-version.md) came before step
    1, and [DEV-communication-libraries-count-senders](DEV-communication-libraries-count-senders.md)
    put `rate` in `hivevm-transport` before step 2.
  - **Before part 3b of step 3:** the maintainer's choice of the registry. Until it, step 3 pauses
    after part 3a.
  - **Before steps 4 and 5:**
    - A decision on which ADRs and which goals of the specification each repository carries. Without
      it, none binds in a new repository.
    - A successor of
      [OPS-releases-glibc-floor-installers §1](OPS-releases-glibc-floor-installers.md), which
      releases every program from one workflow run.
  - **Before step 4:** a successor of
    [OPS-operator-program-fleetctl §2](OPS-operator-program-fleetctl.md), which builds the tool in
    the Client's build matrix.
  - **Before step 5:**
    - The specification changes in its *Strategy* and at G-19 and G-20, which place the shared
      stores in this project.
    - A successor of [SRV-ha-server-own-crate §3](SRV-ha-server-own-crate.md), whose two Servers
      share one core.
  - **Before step 6:**
    - The specification changes in its *Strategy*. Its one Client binary covers Gateway Mode and
      updates itself, and a Client for `opamp` does neither.
    - A successor of
      [CLT-plugins-act-through-the-core §14](CLT-plugins-act-through-the-core.md), whose registry
      is a list in the core and whose wrapped kinds are features. By its clauses 24 and 28 every
      Client reports its kinds and every Supervisor declares `AcceptsPackages`.
    - A successor of
      [CLT-modes-and-gateway-bounds §6](CLT-modes-and-gateway-bounds.md), by which the Gateway's
      HTTP server stands behind no feature.
    - A successor of [SEC-post-quantum-hybrid §3](SEC-post-quantum-hybrid.md), which names the
      crates that declare the feature `post-quantum` and what it turns on.
  - **Before step 7:**
    - The specification changes at Q-5 and at the actor *A Plugin*. Both hold every Plugin to the
      core, which no check does for one from outside.
    - A decision on the package identity of a custom Client for `fleet`. Every Client is of the
      Agent type `supervisor` today, by
      [CLT-installed-service-and-layout §4](CLT-installed-service-and-layout.md) and
      [CLT-self-update-one-lifecycle §2](CLT-self-update-one-lifecycle.md). A fleet that runs the
      released and a custom Client cannot tell their Packages apart, so one could be offered in
      place of the other.
    - A successor of
      [OPS-releases-glibc-floor-installers §7](OPS-releases-glibc-floor-installers.md), which reads
      each SBOM from the one committed lockfile.
    - Where a Client for `opamp` is to send a token, a successor of
      [SEC-admission-bootstrap-ca-optional §3](SEC-admission-bootstrap-ca-optional.md), by which
      the Client sends no credential. Until then it presents a client certificate alone.
  - **Before step 8:** a successor of [SRV-ha-server-own-crate §4](SRV-ha-server-own-crate.md),
    whose two programs share one start. By its clause 5 `fleet-server` reads the keys of the shared
    stores, and by its clause 7 `server` and `server-ha` have one version.
- Follow-ups, by topic:
  - an offer of a Package to an Agent that does not know this project's signature. Today
    `AcceptsPackages` alone makes an Agent a candidate
    ([PKG-signed-packages-and-delivery §35](PKG-signed-packages-and-delivery.md)).

## Enforcement

The commands that build, test and lint a workspace are
[DEV-programs-run-on-tokio-axum §4](DEV-programs-run-on-tokio-axum.md)'s, and the test runner is
[DEV-tests-nextest-sensor-chromium](DEV-tests-nextest-sensor-chromium.md)'s.

Each test below carries the marker of this record from its acceptance on. The tests that exist today
stand at their paths until their step.

- `crates/fleet-protocol/tests/dependency_direction.rs` holds clauses 1, 2, 3, 8, 9 and 11:
  - `every_crate_is_a_library_or_an_application_crate` fails on:
    - a crate that clause 2 does not list;
    - a `publish` that differs from clause 1;
    - a version clause 1 does not allow.
  - `each_crate_names_only_the_workspace_crates_below_it` fails on a dependency clause 8 does not
    allow, and on a re-export of a library's item.
  - `the_neutral_crates_name_nothing_of_this_project` and
    `a_library_documents_itself_without_this_project` fail on a `hivevm-` library whose code,
    rustdoc or `README.md` names this project.
  - `a_library_returns_errors_of_its_own_types`, `a_library_error_leaves_its_cause_to_the_source`
    and `a_crate_claims_every_library_error_that_leaves_a_cause` hold clause 11.
  - `a_library_reexports_no_dependency` fails on a `pub use` of a dependency's crate.
  - The five tests that show each check fails stay beside them:
    - `the_crate_list_check_finds_each_fault`;
    - `the_surface_checks_find_a_citation_and_a_foreign_error`;
    - `the_reexport_check_finds_a_dependency`;
    - `the_message_check_finds_a_printed_source`;
    - `the_claim_check_finds_an_unclaimed_library_error`.
- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when the normal dependency graph of
  the Client alone turns on `issue` or `pkcs11` of `hivevm-pki` (clause 7).
- `crates/hivevm-opamp/src/lib.rs` `the_crate_version_is_the_baselines` fails when the crate's
  `MAJOR.MINOR` and `hivevm_opamp::BASELINE` disagree (clause 1).
- The check that packages the libraries holds part 3a of clause 17 and the metadata of clause 1.
  It comes with part 3a, as `scripts/check-libraries-package.sh`, and CI runs it. It fails:
  - on a library that does not package in the run of all libraries;
  - on a library that does not build from its package;
  - on a library whose manifest lacks a description, a licence, a repository, or a `readme` beside
    its `README.md`.
- [`.github/scripts/check-build-hardening.sh`](../../.github/scripts/check-build-hardening.sh)
  fails when `rust-toolchain.toml` pins no exact compiler version (clause 2). It holds every crate
  root to `#![forbid(unsafe_code)]` but these, which hold documented unsafe:
  - `hivevm-nofollow`;
  - the Client's library and its binaries;
  - the binaries of the Server programs.
- `crates/fleet-protocol/tests/pkcs11_written_once.rs` fails when a token user restates a primitive
  of the PKCS#11 adapter (clause 3). It moves to `hivevm-pki`.
- These tests hold clause 4:
  - `crates/hivevm-opamp/src/attributes.rs` `an_empty_string_is_not_a_value`;
  - `crates/hivevm-opamp/src/endpoint.rs` `a_gzip_bomb_buys_no_more_memory_than_a_plain_body_would`,
    `what_is_not_gzip_under_a_gzip_header_is_refused` and
    `an_encoding_this_endpoint_does_not_implement_names_itself`.
- `crates/fleet-tools/tests/depends_on_neither_end.rs` holds clause 6.

Each step adds the test of its clause in the same change. Steps 1 and 2 added theirs:

- **Step 1:**
  - A test reads each fixed example (clause 16).
  - A test fails when a crate but `fleet-protocol` spells a path, a format identifier or a prefix of
    clause 12.
  - A test fails when `fleet-protocol` names `tokio`, `axum`, `std::fs` or `std::net::TcpStream`
    (clause 12).
  - A test takes served floors with an unknown field and refuses a signing file with one (clause
    15).
  - A test compares the signing formats of the bundled UI with `fleet-protocol`. A test of the UI
    fails when its import takes a signing file with an unknown field (clauses 12 and 15).
  - A test compares the Agent type and the prefix the Client states with `fleet-protocol`
    (clause 12).
- **Step 2:** in `crates/fleet-protocol/tests/contract_spelled_once.rs`:
  - `no_manifest_and_no_source_names_the_shared_crate` fails when a manifest or a Rust file names
    `fleet-core`;
  - the tests whose names end in `_are_gone_from_the_core` fail when `crates/fleet-core/` exists.
- **Step 3, part 3a:** the check that packages the libraries, above.
- **Step 6:**
  - A test builds a Client from `fleet-client-core` and a Plugin in a crate of its own, which names
    `fleet-client-plugin-api` alone (clause 13).
  - A check fails when the dependency graph of `fleet-client-core` without `fleet` holds
    `fleet-protocol` (clauses 8 and 13).
  - A test fails when a Client without `fleet` declares `AcceptsPackages` (clause 13).
- **Step 7:** a CI job builds `fleet-client` from its manifest, and a second Client for `opamp` with
  a Plugin from outside the workspace. It reads the version each states. It runs the second against
  `opamp-go`'s server (clauses 13 and 16).
- **Step 8, the suite:** both Servers run it (clause 16).
- **Step 8, the reference Server:** a test fails when `fleet-server` names a client of a database or
  an object store. It fails on a lease too (clause 14).

**Not mechanically decidable:** review makes nine judgements:

- whether a library holds one concern (clause 3);
- whether two programs have to agree on an item, or only have one alike (clauses 3 and 12);
- whether an item is generic enough for a `hivevm-` library, and whether its doc comment names a
  role of this project (clauses 7 and 9);
- whether a change of the contract is one an older reader can read (clause 15);
- whether each program prints a library's error through `with_causes`, since no test sees the type
  at a site that formats an error (clause 11);
- whether a session on a moved path read the ADRs of the old path (clause 10);
- whether a step contradicts a record in force (clause 17);
- whether the maintainer ran each first `cargo publish` by hand, at a commit the probe passed
  (clause 17, part 3b);
- whether a registry token stands in the repository, in CI or in a log (clause 17, part 3b).

A test cannot tell a concern, a role or a meaning from a word. No check compares the `[features]`
table of `hivevm-pki` with clause 7, and review compares them.
