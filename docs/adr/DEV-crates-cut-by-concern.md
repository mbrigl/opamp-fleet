# DEV-crates-cut-by-concern: The workspace's crates are cut by concern: libraries named `hivevm-`, free of this project, with typed errors and versioned with the application, beside `fleet-core`, the programs, and an operator tool that depends on neither end

- **Status:** 🟢 accepted
- **Date:** 2026-12-12
- **Deciders:** Markus Brigl
- **Applies to:** Cargo.toml, every library crate with its manifest, public interface, rustdoc and error types (`crates/hivevm-opamp/` with its `LICENSE`, `NOTICE` and `README.md`, `crates/hivevm-opamp-connect/`, `crates/hivevm-transport/`, `crates/hivevm-tls/`, `crates/hivevm-pki/`, `crates/hivevm-nofollow/`, `crates/hivevm-archive/`), crates/fleet-core/ and the items that leave or enter it, `crates/fleet-server-ha/`, crates/fleet-tools/ and the `[dependencies]` of `crates/fleet-tools/Cargo.toml`, the crate lists of `scripts/check-client-platform.sh`, `scripts/host/github/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and `.github/workflows/release.yml`, the link checks of `hivevm-pki` in `scripts/check-rust.sh`, the dependencies of `fuzz/Cargo.toml`, the crate rules in `crates/fleet-core/tests/dependency_direction.rs`, the mapping of a library's error in `crates/fleet-core/src/error.rs`, `crates/fleet-agent/src/error.rs`, `crates/fleet-server/src/trust/error.rs` and `crates/fleet-tools/src/error.rs`, every new library crate, every new crate, module placement or dependency, and every `pub use` of a library's item or of a dependency's crate in a library
- **Role:** toolchain

## Context

**What the human asked for on 2026-12-12.** A strict separation of the code's functions, so that
parts can be taken out as libraries. The libraries are meant for two uses: the human's other
projects, and publication on crates.io. Both need a stable interface that names nothing of this
product. The human named four areas as candidates:

- process supervision;
- packages and self-update;
- storage backends;
- PKI, the CA and PKCS#11.

[`docs/SPECIFICATION.md`](../SPECIFICATION.md) carries the wish as Q-8: the protocol and its
drivers, the transport, TLS, certificates, and the file and archive handling are crates that name
nothing of this project and report their errors as types of their own, so another project can take
them from the registry. This record serves Q-8.

**What an analysis of `main` at `0eb35bee7` found on 2026-12-12.** Three read-only surveys measured
the crates, their modules and the edges between them.

- **The five publishable crates were cut well, but their surface blocked a publication.** What
  blocked them:
  - the `fleet-` prefix of three of them;
  - ADR identifiers and links into `docs/adr/` in their rustdoc;
  - the words Server, Client, Gateway and register in that rustdoc;
  - about fifty public functions that return `Result<_, String>`;
  - two `pub use` of a dependency's crate, `zeroize` in `hivevm-opamp-connect` and
    `tokio_tungstenite` in `hivevm-transport`;
  - `hivevm_pki::issue::read_key`, which opens a file;
  - a message in `fleet-util`'s `archive` that names `supervisor.toml`.
- **`fleet-util` was cut by who uses an item.** An item moved to `fleet-core` when the Server came
  to use it, and back when the Server stopped. A library's boundary has to hold while its users
  change, so that rule is the opposite of what one needs. Two of its items are generic: `nofollow`,
  the file operations that follow no link, and `archive` with `tree`, the unpackers and the links a
  tree keeps. The packers of the same formats sit in `fleet-tools`.
- **`fleet-core` is mostly this project's shared vocabulary:** the host URI, the proofs, the package
  statements, the naming and ending rules, the `supervisor.*` keys and the revocation list. A codec
  sits beside it, `pkcs12`, which seals and opens a PKCS#12 file. An adapter sits there too,
  `pkcs11`, and so do generic helpers: `rate`, `version` with a git build script, and `audit_chain`.
- **Code is written twice.** Ed25519 verification of a statement appears four times, in the Client,
  the Server's configuration and `fleet-core`. A private directory is created by three copies, in
  the Server, the Client and the operator tool. The ML-DSA-65 lengths appear in three crates.
- **The Client's modules are tangled.** 11 of its 13 top-level modules sit in one cycle.

**The human's choices on 2026-12-12:**

- one own prefix for all libraries, `hivevm-`;
- the libraries stay in this workspace and are published from it until their interfaces are stable;
- the rename comes first, so nothing moves twice;
- errors are `thiserror` enums;
- the libraries carry the application's version, except `hivevm-opamp`, whose version stays the
  Baseline's;
- `fleet-util` is dissolved, and `fleet-core` stays.

The inner layering of the application crates is a separate decision, taken up before the Client's
process supervision is extracted.

**Where the code stands.** The cut has landed (2026-12-13). The seven libraries are `hivevm-opamp`,
`hivevm-opamp-connect`, `hivevm-transport`, `hivevm-tls`, `hivevm-pki`, `hivevm-nofollow` and
`hivevm-archive`, and all but `hivevm-opamp` take the workspace's version. `fleet-util` is
dissolved, and the items it held moved:
- `fleet_util::nofollow` to `hivevm_nofollow`, with the one private-directory creation, and
  `crates/fleet-util/src/nofollow.rs` to `crates/hivevm-nofollow/src/lib.rs`;
- `fleet_util::archive` to the root of `hivevm_archive` and `fleet_util::tree` to
  `hivevm_archive::tree`, `crates/fleet-util/src/archive.rs` to `crates/hivevm-archive/src/lib.rs`
  and `crates/fleet-util/src/tree.rs` to `crates/hivevm-archive/src/tree.rs`; the packers of
  `crates/fleet-tools/src/package.rs` to `hivevm_archive::pack`;
- `fleet_util::password` and `fleet_util::identity` to `fleet_core::password` and
  `fleet_core::identity`, in `crates/fleet-core/src/`;
- `pem_block` and the codec of `crates/fleet-core/src/pkcs12/file.rs` to `hivevm_pki::pkcs12`.

`hivevm_pki::issue::read_key` is gone: each program reads its key file. No library re-exports a
dependency's crate. Each library's errors are its own types, and its rustdoc cites no record. The
tests the Enforcement names decide the rules of clauses 8, 9 and 11.

**The version.** Clause 1 holds `hivevm-opamp`'s `MAJOR.MINOR` to the Baseline's and lets a breaking
change wait for the next Baseline. Moving the drivers out broke the protocol crate's API.
`crates.io`'s index, queried on 2026-12-09, registered no crate named `opamp`, so no registry user
held a version of it, and the move landed at `0.20.0`.

**How the workspace came to its crates.** The workspace began with six crates, the protocol crate
holding the whole OpAMP communication layer with its TLS and its listener. On 2026-12-07 the TLS
moved to a crate of its own, today `hivevm-tls`, and the certificate code to another, today
`hivevm-pki`. The same day the listener and the connect moved to a third, today `hivevm-transport`.
On 2026-12-09 the drivers moved to today's `hivevm-opamp-connect`. On 2026-12-12 the five libraries
took their `hivevm-` names. Since 2026-12-12 one record held every clause. The normalization of
2026-12-20 cut it by topic: this one holds the cut of the crates,
[DEV-communication-in-shared-libraries](DEV-communication-in-shared-libraries.md) the protocol, the
transport and the TLS, and [DEV-programs-on-tokio-and-axum](DEV-programs-on-tokio-and-axum.md) the
stack of the programs.

**The paths the splits moved.** Clause 10 lets a record that names an old path govern the code at
its new one. The normalizations of 2026-12-10 and 2026-12-12 repointed every record in force. The
splits moved, old paths in the names of their day, new ones in today's:

- `crates/opamp/src/tls.rs` and `opamp::tls` to `crates/hivevm-tls/src/lib.rs` and the root of
  `hivevm_tls`, and `crates/opamp/src/tls/` to `crates/hivevm-tls/src/`;
- `ClientTls`, `Timeouts` and the HTTPS client builder of `crates/opamp/src/client/connection.rs` to
  `crates/hivevm-tls/src/client.rs`;
- `crates/fleet-core/src/x509.rs` and `fleet_core::x509` to `crates/hivevm-pki/src/lib.rs` and the
  root of `hivevm_pki`, and `crates/fleet-core/src/x509/` to `crates/hivevm-pki/src/`; the host URI
  and its reading stayed in `fleet_core::host`;
- the decode of a request and the reading of a requested URI in `crates/fleet-core/src/csr.rs` to
  `crates/hivevm-pki/src/csr.rs`;
- `crates/opamp/src/server/listen.rs` and `crates/opamp/src/server/pace.rs` to
  `crates/hivevm-transport/src/server/`, as `hivevm_transport::server::listen` and
  `hivevm_transport::server::pace`;
- `crates/opamp/src/client/backoff.rs` and `opamp::client::Backoff` to
  `crates/hivevm-transport/src/client/backoff.rs` and `hivevm_transport::client::Backoff`;
- `opamp::client::retry_after_seconds` to `hivevm_transport::response::retry_after_seconds`;
- the opening of a WebSocket in `crates/opamp/src/client/ws.rs` (`open`, `open_each`, `connect`,
  `connect_from`, `Connect`, `Socket`, `Connector`) and the bounds of `Silence` to
  `crates/hivevm-transport/src/client/ws.rs` and `hivevm_transport::client::ws`;
- `Silence::of` and `Silence::WITHOUT_HEARTBEAT` to `hivevm_opamp_connect::client::ws::silence_of`
  and `hivevm_opamp_connect::client::ws::WITHOUT_HEARTBEAT`;
- the rest of `crates/opamp/src/client/ws.rs`, with `http.rs` and `connection.rs`, and
  `opamp::client::Connection`, to `crates/hivevm-opamp-connect/src/client/` and
  `hivevm_opamp_connect::client`, under the same names;
- `crates/opamp/src/server.rs` and `opamp::server`, but for `server::protocol`, to
  `crates/hivevm-opamp-connect/src/server.rs` and `hivevm_opamp_connect::server`;
- `crates/opamp/src/websocket.rs` and `random.rs` to `crates/hivevm-transport/src/`;
- the loopback rule of `crates/opamp/src/endpoint.rs` (`check_url`, `is_plaintext`, `host_of` and
  `is_loopback_literal`) to `crates/hivevm-transport/src/loopback.rs` and
  `hivevm_transport::loopback`;
- the tests of `crates/opamp/tests/server_listen.rs` that need no item of the protocol crate to
  `crates/hivevm-transport/tests/server_listen.rs`, and `crates/opamp/tests/server_endpoint.rs`,
  `server_listen.rs`, `client_connection.rs` and `ml_dsa_handshake.rs` to
  `crates/hivevm-opamp-connect/tests/`, under their names;
- the features `client`, `server` and `post-quantum` of the protocol crate to
  `hivevm-opamp-connect`;
- on 2026-12-12, `crates/opamp/`, `crates/opamp-connect/`, `crates/fleet-transport/`,
  `crates/fleet-tls/` and `crates/fleet-pki/`, with their Rust names, to `crates/hivevm-opamp/`,
  `crates/hivevm-opamp-connect/`, `crates/hivevm-transport/`, `crates/hivevm-tls/` and
  `crates/hivevm-pki/` and the matching `hivevm_` names.

`client::protocol`, `server::protocol`, and `Session`, `ReportSink`, `StopSignal`, `AfterReply` and
`Ended` of `crates/hivevm-opamp/src/client/mod.rs` kept their paths within the protocol crate.

## Decision

We will cut the workspace's crates by concern: we name each library `hivevm-<concern>`, keep its
interface, documentation and errors free of this project, give it typed errors, and version it with
the application, `hivevm-opamp` keeping the Baseline's version.

A library is a crate another project uses as it stands. The workspace holds:

- `hivevm-opamp`, the OpAMP protocol: the wire layer and each side's protocol logic, without a
  feature, a runtime, a clock or a log.
- `hivevm-opamp-connect`, the protocol's drivers: behind `client` and `server` each side end to end,
  on the listener and connect of `hivevm-transport`. It builds its TLS with `hivevm-tls` from values
  the application hands it, never from a file or a configuration format of its own.
- `hivevm-transport`, the listener and the connect every end shares, below any protocol.
- `hivevm-tls`, the TLS every end shares and every HTTPS client.
- `hivevm-pki`, keys, certificate requests and certificates, with issuing behind a feature.
- `hivevm-nofollow`, the file operations that follow no link.
- `hivevm-archive`, which unpacks a package's artifact and keeps a tree's links, and packs them
  behind a feature.
- `fleet-core`, this project's shared vocabulary.
- `fleet-server`, the Server, and its program on files.
- `fleet-server-ha`, the program of the Server on shared stores, above `fleet-server`
  ([SRV-ha-server-own-crate](SRV-ha-server-own-crate.md)).
- `fleet-agent`, the Client, a library under a thin binary.
- `fleet-tools`, the operator tool, depending on neither end.

1. **The libraries are publishable, at the application's version.** The libraries are
   `hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport`, `hivevm-tls`, `hivevm-pki`,
   `hivevm-nofollow` and `hivevm-archive` (clause 2). Each sets `publish = true`.
   - `hivevm-opamp` carries its metadata and opamp-spec's licence beside the schema.
   - Every library but `hivevm-opamp` carries the workspace's version, which is the application's.
   - The `MAJOR.MINOR` of `hivevm-opamp` is the Baseline's, and its patch number is its own. A
     breaking change waits for the next Baseline.
   - Before the first `cargo publish` of `hivevm-opamp`, no registry user holds a version of it. A
     breaking change then lands at the version it has, as the move of the drivers into
     `hivevm-opamp-connect` did
     ([DEV-communication-in-shared-libraries §12](DEV-communication-in-shared-libraries.md)).
   - `fleet-core`, `fleet-server`, `fleet-server-ha`, `fleet-agent` and `fleet-tools` set
     `publish = false`.
   - The maintainer decides the first `cargo publish` of each library.
   - `hivevm-pki` goes to the registry before `hivevm-tls`, `hivevm-tls` before `hivevm-transport`,
     `hivevm-transport` before `hivevm-opamp`, and `hivevm-opamp` before `hivevm-opamp-connect`.
     `hivevm-nofollow` and `hivevm-archive` may go at any point.

2. **One workspace, one lockfile, one toolchain.** The crates are:
   - `crates/hivevm-opamp`, the protocol library, without input or output;
   - `crates/hivevm-opamp-connect`, the library of the protocol's drivers;
   - `crates/hivevm-transport`, `crates/hivevm-tls` and `crates/hivevm-pki`, the transport, TLS and
     certificate libraries;
   - `crates/hivevm-nofollow` and `crates/hivevm-archive`, the file and archive libraries (clauses 3
     and 4);
   - `crates/fleet-core`, this project's shared vocabulary;
   - `crates/fleet-server`, `crates/fleet-server-ha`, `crates/fleet-agent` and `crates/fleet-tools`.

   Each library is named `hivevm-<concern>`, its directory `crates/hivevm-<concern>`, its Rust name
   `hivevm_<concern>`. `[workspace.dependencies]` pins each version once. `rust-toolchain.toml` pins
   the compiler. A further crate needs a concrete need a module cannot meet: compile time, reuse, or
   a dependency boundary. Hexagonal seams live as modules first.

3. **A library holds one concern, and an item enters by what it does.** Who uses an item never
   decides its crate. What the Baseline defines goes to `hivevm-opamp` or `hivevm-opamp-connect`
   (clause 4). What clause 7,
   [DEV-communication-in-shared-libraries §10](DEV-communication-in-shared-libraries.md) and
   [DEV-communication-in-shared-libraries §11](DEV-communication-in-shared-libraries.md) name goes
   to `hivevm-pki`, `hivevm-tls` or `hivevm-transport`.
   - `fleet-core` holds what is this project's and is shared by two of the Server, the Client and
     the operator tool. The operator tool counts here, because it makes what an end must accept.
     `fleet-core` is published by none of them (clause 1).
   - A generic item that a program or `fleet-core` holds stays where it is until a change takes it
     out. That change names a library of the form of clause 2, in a ticket that cites this clause.
     The surveyed candidates are the PKCS#11 adapter, the token bucket, the audit chain, the blob
     store, the OS service and the process runner. None of them is decided here.

   Adding code is ordinary work under this clause. Nothing enters to make a crate look less small.
   Review judges each addition by what it costs the crates that link it. A build dependency is the
   cheaper case, since it links into no artifact.

4. **What goes where.**
   - `hivevm-opamp`, always:
     - `proto` and `frame`, the generated types and the WebSocket framing
       ([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md));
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
     [DEV-communication-in-shared-libraries §10](DEV-communication-in-shared-libraries.md) and
     [DEV-communication-in-shared-libraries §11](DEV-communication-in-shared-libraries.md) name. The
     path-based wrappers of their readers and the error wording stay in each end, where what the
     file means is known.
   - `hivevm-pki`, behind its `pkcs12` feature: the PKCS#12 codec, `seal` and `open` over bytes, and
     the PEM writer `pem_block`, which writes one PEM block in a buffer wiped on drop
     ([SEC-client-secrets-kept-close](SEC-client-secrets-kept-close.md)).
   - `hivevm-nofollow`: `nofollow`, the file operations that follow no link
     ([CLT-accounts-network-and-sysusers](CLT-accounts-network-and-sysusers.md)).
   - `hivevm-archive`:
     - `archive`, the unpackers of a package's artifact and the 7z Unix-mode convention, by which
       the Client installs
       ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
     - `tree`, the links a kind's tree package keeps, which the Client creates
       ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
     - behind its `pack` feature, the packers of the same formats, from
       `crates/fleet-tools/src/package.rs`. Only the operator tool turns on `pack`.
   - `fleet-core`:
     - `attributes`, this project's own `supervisor.*` keys, which the Client states and the Server
       reads: `SUPERVISOR_PREFIX`, `SUPERVISOR_KIND_PREFIX` and `SUPERVISOR_PACKAGE_VERSION`
       ([CLT-client-measures](CLT-client-measures.md));
     - `version`, the version helper
       ([OPS-cargo-decides-product-version](OPS-cargo-decides-product-version.md));
     - `platform`, the platform alias table
       ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md));
     - `package`, the statements a package signature and a floor signature cover; the operator tool
       signs them and the Client verifies them
       ([PKG-versions-high-water-mark-floor](PKG-versions-high-water-mark-floor.md));
     - `ending`, the rule that says when a certificate is ending, as plain date arithmetic without a
       dependency ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
     - `naming`, what a certificate is called, which the Server and the operator tool apply alike
       ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md));
     - `pkcs12`, the bootstrap certificate's file under this project's rules, sealed and opened by
       the codec of `hivevm-pki`
       ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md));
     - `password`, with `read_password_file`, which reads the first line of a password file;
     - `identity`, with `BootstrapIdentity`, a certificate and its key as PEM, and its opening from
       a bootstrap PKCS#12 file
       ([SEC-enrolment-bootstrap-or-token](SEC-enrolment-bootstrap-or-token.md),
       [SEC-client-secrets-kept-close](SEC-client-secrets-kept-close.md));
     - `host`, `csr`, `renewal` and `bootstrap_proof`: the URI that names a client certificate's
       host and its reading, and the proofs a renewal and an enrolment request carry in their CSR.
       The Server and a Gateway read them alike, through `hivevm-pki`
       ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
     - `rate`, the token buckets a sender is counted in on the Server and on a Gateway
       ([SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md),
       [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
     - `revocation_list`, the path and the body of the list of revoked certificates the Server hands
       a Gateway and the Gateway reads
       ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md),
       [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md));
     - `audit_chain`, the link of an audit record's hash chain, which the Server's record and the
       Client's share ([SEC-audit-records-chained](SEC-audit-records-chained.md));
     - `pkcs11`, behind its feature, what the Server's token adapter and the operator tool alike do
       on a PKCS#11 token
       ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md),
       [OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).

     The value and its reader are two modules, so a core module of the Client may name the value
     ([DEV-ports-and-adapters](DEV-ports-and-adapters.md)).

5. **What the measurement leaves where it is.** These items exist once, so they stay in their end:
   - the Server's router and admission;
   - the Server's CA, whose use cases in `fleet-server` issue through `hivevm-pki`;
   - the Client's CSR flow and the persistence of its connection settings;
   - the choice of which TLS and credential material each end hands `hivevm-opamp-connect`,
     `hivevm-transport` and `hivevm-tls`;
   - the Server's `attr_map`, a decision about the REST view.

   A later measurement that finds one written twice moves it under clause 3.

6. **The operator tool is its own crate, depending on neither end.** `crates/fleet-tools` produces
   `opamp-fleetctl` ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)) and has no
   library.
   - Its `[dependencies]` must not name `fleet-agent` or `fleet-server`, in any target table.
   - Its `[dependencies]` must not name `hivevm-opamp` or `hivevm-opamp-connect`. The tool speaks no
     OpAMP.
   - It uses `hivevm-tls`, `hivevm-pki`, `hivevm-transport` with its `response` feature alone,
     `hivevm-nofollow`, `hivevm-archive` with `pack`, and the items of `fleet-core` that clause 4
     names, rather than restating them.
   - It reads the operator's PKCS#12 file and its password file with the readers the Client uses for
     its own.
   - Its `[dev-dependencies]` may name `fleet-agent` and `fleet-server`. Its integration tests may
     run the real Server and the real Client on what the tool wrote.
   - Nothing in `fleet-agent`, `fleet-server`, `fleet-core` or a library depends on `fleet-tools`.

   The tool-only dependencies, such as the 7z writer and the release listing, are `fleet-tools`' own
   or stand behind a feature only the tool turns on, such as `hivevm-archive`'s `pack`. So
   `cargo build -p fleet-agent` does not build them. The code that makes the fleet's certificate
   authorities lives in `fleet-tools` too. No end runs it.

7. **`hivevm-pki` holds keys, certificate requests and certificates.** It took the certificate code
   of `fleet-core` and the generic half of `fleet_core::csr`.
   - Without a feature, it holds:
     - the rules of a serial and a name: `name_hash`, `normalize_serial` and the 20-octet bound;
     - `read`, the reading of a certificate, its issuer and serial, `verify` of a signature, and
       `Ca` with `issued`;
     - `key`, a host or CA key of either kind, with its PEM, public key, fingerprint and signature;
     - `csr`, the strict decode of a request and the reading of a URI it requests.
   - In every build, `ml_dsa` holds the ML-DSA-65 key, its system-random adapter, the reading and
     building of a request, `verify`, and the subject and SAN types its `Authority` and `Leaf` take,
     and answers whether the build carries ML-DSA-65. Only the code that links `ml-dsa` and
     `x509-cert` stands behind `post-quantum`; without it each ML-DSA-65 operation fails
     ([SEC-post-quantum-hybrid §4](SEC-post-quantum-hybrid.md)).
   - Behind `issue`, it holds what signs a certificate:
     - `issue`, with the random serial, the clock skew, the leaf by its role and the authority built
       from a CA's certificate and key; the reading of a key file goes to the programs (clause 9);
     - the ML-DSA-65 `Authority` and `Leaf`, which sign only where `post-quantum` is on as well.
   - Behind `pkcs12`, it holds the PKCS#12 codec and `pem_block` (clause 4).
   - The Server and the operator tool turn on `issue`.
   - The Client must not turn on `issue` in a normal dependency table. Its tests may.
   - A default build of `hivevm-pki` carries no ML-DSA code.

8. **The workspace crates depend in one direction, libraries on libraries alone.** A test decides
   each rule.
   - No library names a `fleet-` crate.
   - `hivevm-pki` names no workspace crate.
   - `hivevm-tls` names no workspace crate but `hivevm-pki`. It names that one only behind
     `post-quantum`.
   - `hivevm-transport` names no workspace crate but `hivevm-tls`.
   - `hivevm-opamp` names no workspace crate.
   - `hivevm-opamp-connect` names no workspace crate but `hivevm-opamp`, `hivevm-tls` and
     `hivevm-transport`.
   - `hivevm-nofollow` and `hivevm-archive` name no workspace crate.
   - `fleet-core` names no workspace crate but `hivevm-pki`.
   - Every crate names an item of `hivevm-tls`, `hivevm-pki` or `hivevm-transport` by its own path.
     No crate re-exports one, `hivevm-opamp-connect` included.
   - No library has a `pub use` of a dependency's crate. A dependency's type in a signature is part
     of the interface and stays.

9. **A library names nothing of this project.** This holds for every library's shipped code, its
   rustdoc, its `README.md` and its error messages. None of them names:
   - the product or a `urn:opamp-fleet:` URI;
   - a configuration file or key of this project;
   - the roles Server, Client, Gateway or Supervisor as this project's;
   - an ADR identifier, or a link into `docs/`.

   Why a library chose something stays in `//` comments and in its tests, whose `Verifies:` markers
   cite the record.
   - A library reads no configuration format and depends on no crate of this project but other
     libraries (clause 8).
   - A library opens no file. The exceptions are `hivevm-nofollow` and `hivevm-archive`, whose
     concern is files. `hivevm_pki::issue::read_key` goes to the programs.
   - `hivevm-transport` names no item of `hivevm-opamp` or `hivevm-opamp-connect`. What a status, a
     message or a heartbeat means to OpAMP stays in `hivevm-opamp` or `hivevm-opamp-connect`.
   - What a certificate means to this project stays in `fleet-core`: the host URI and its reading,
     the proofs, the naming and the ending rule.

10. **An ADR that names a moved path governs the code at its new path.** Until a normalization
    restates the record, the map of the Context holds for every ADR in force. A session that touches
    a new path must read the ADRs that bind the old path. The binding sensor matches paths alone.

11. **A library's errors are its own types, and each cause stands once.** Every public function of a
    library that can fail returns an error type of that library. No public signature returns
    `String` or `Box<dyn Error>` as its error.
    - The error type a public function returns is an enum that derives `thiserror::Error`, one per
      crate or per module.
    - Two libraries write their error types by hand instead. `hivevm-opamp` depends on `prost`,
      `uuid` and `flate2` alone
      ([DEV-communication-in-shared-libraries §1](DEV-communication-in-shared-libraries.md)). A
      default build of `hivevm-transport` has no dependency, so
      `hivevm_transport::loopback::UrlError` is written by hand
      ([DEV-communication-in-shared-libraries §11](DEV-communication-in-shared-libraries.md)).
    - A variant carries a dependency's error as its `source()`. Its message must not print that
      cause.
    - A variant with no words of its own is `#[error(transparent)]`.
    - Each program maps a library's error to its own wording where it handles the error. It must
      append the causes the library leaves to `source()`.
    - `fleet_core::error::with_causes` appends them. `fleet-core` calls it directly, and each
      program calls it through its own `error` module: `crates/fleet-agent/src/error.rs`,
      `crates/fleet-server/src/trust/error.rs` and `crates/fleet-tools/src/error.rs`.

**Out of scope:**

- the CSR flow and the Server's CA, which stay in the application with
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md);
- a release routine for the libraries;
- whether a release ships the operator tools, which
  [OPS-operator-program-fleetctl §2](OPS-operator-program-fleetctl.md) decides;
- the inner layering of `fleet-server`, `fleet-agent` and `fleet-tools`;
- which further libraries are taken out, and when (clause 3);
- a repository of the libraries' own.

## Latitude

None.

## Alternatives considered

- **Keep the `fleet-` names and make only the content neutral.** It is the cheapest option. But a
  name that says "fleet" tells a reader of crates.io that the crate belongs to a product, which is
  what the human wants to avoid.
- **A neutral name per crate, without a common prefix**, such as `x509-mldsa` or
  `hardened-transport`. Such names are easier to find. Each one has to be free on the registry,
  though, and nothing shows that the crates belong together. The human chose the prefix.
- **Rename at the first publication.** The record chose so until 2026-12-12: neutral names would
  wait until an outside user was in sight. Every library carved out before then would move twice,
  once out of its crate and once to its name. The human chose to rename first.
- **Each library in a repository of its own now, or one repository for all libraries.** Either gives
  a release cycle of its own. But every change across the cut would then span two repositories while
  the interfaces still move. Each crate would need its own CI, release and version pins, and the
  end-to-end suites that hold both ends would run against released versions instead of the tree. The
  human asked about it on 2026-12-07 and was advised against it, and on 2026-12-12 chose to stay in
  the workspace until the interfaces are stable.
- **Each library with its own SemVer,** as the record had it until 2026-12-12, below 1.0. It shows a
  library's changes truly. The human chose the application's version, which leaves one version to
  reason about. The cost is that a release publishes libraries that did not change.
- **`hivevm-opamp` in step with the application as well.** Its version would then no longer tell a
  user which protocol version it speaks. The human kept the Baseline's.
- **Hand-written error enums.** They need no dependency, but they repeat the `Display` and `source`
  code that `thiserror` derives. `thiserror` is already in the lockfile through the dependencies.
- **Keep `fleet-util` and its rule of who shares an item,** as the record had it until 2026-12-12:
  `fleet-core` held what the Server shares, `fleet-util` what only the Client and the operator tool
  share, and a test moved an item when its users changed. It kept the tar, zip and 7z readers and
  the no-follow file layer out of the Server. It moves items when users change, the opposite of a
  stable boundary (Context). The libraries of clause 2 keep those readers out of the Server as well,
  since the Server does not name them.
- **Dissolve `fleet-core` as well.** Its vocabulary is this project's. Moving it into each program
  would write it twice, and moving it into a library would break clause 9.
- **One crate for both TLS and the certificate code,** such as a crypto crate. Considered: one crate
  fewer, and the duplicate goes away without a crate edge. Rejected: the protocol's drivers depend
  on the TLS, so a classical OpAMP user would link `rcgen`, `x509-parser` and `time` for nothing.
  The trees the eight-crate record measured put that at 141 against about 168 crates for
  `client,server`.
- **Certificate issuing inside `hivevm-tls`.** Rejected: only the Server and the operator tool
  issue. The Client would link CA code, and a TLS crate would carry `rcgen`'s and `x509-cert`'s
  builders.
- **Keep the old module paths as modules that re-export the new crates.** The paths other ADRs name
  would stay true while the code moved. Rejected: an item would have two paths in use, and an ADR's
  *Applies to* would name a shim instead of the code it governs (clause 8).
- **The host URI stays with the certificate reading in `hivevm-pki`.** Rejected: it is this
  product's name in a crate meant for anyone (clause 9).
- **The operator tool depends on the Client, and a test holds it to a list of Client paths.** The
  workspace once had it so. Rejected: the tool linked 56 crates only the Client needs, recompiled
  with every change to the Client, and was built on one of the two ends it serves.
- **The Client-and-tool items in `fleet-core`,** the tool counting as an end. Rejected: the Server
  links `fleet-core`, and would link the tar, zip and 7z readers and the no-follow file layer it
  never calls. Clause 4 puts them in libraries of their own instead.
- **Choose the crate by dependency rather than by who shares.** `fleet-util` would have taken only
  shared code whose dependencies the Server must not link. Rejected then because a test could decide
  who names a module and not a dependency judgement; superseded on 2026-12-12 by clause 3, under
  which neither users nor dependencies choose the crate, but the concern.
- **A name that says what the shared crate holds, such as `fleet-files`.** Not chosen in its day:
  the human chose `fleet-util`, held by a test to what the Client and the operator tool share. The
  name invited code that belongs nowhere else, and on 2026-12-12 the crate was dissolved into
  libraries named by their concern.
- **Hold `[dev-dependencies]` to the same rule.** Rejected: the end-to-end tests of
  OPS-operator-program-fleetctl run the real Server and the real Client in-process.
  `CARGO_BIN_EXE_opamp-fleetctl` resolves only inside the crate that declares the binary
  ([DEV-programs-on-tokio-and-axum §7](DEV-programs-on-tokio-and-axum.md)), so those tests cannot
  move to another crate.
- **The operator tool reads the PKCS#12 file and the password file with code of its own.** Rejected:
  two readers of one secret file that must agree on links, modes and size bounds drift apart, and
  the Client's are the ones its tests hold.
- **Let a library read the files and the TOML sections itself.** Rejected: a library would impose
  this project's file layout and configuration format on every user, and a test would need files
  where it passes bytes (clause 9).
- **Move the CSR flow into `hivevm-opamp` or `hivevm-pki` too.** Not chosen: OpAMP carries the CSR,
  but which key a host makes and which proofs its request carries is this project's policy. It can
  follow once a second user wants it.
- **One shared crate for the protocol and this project's own code.** The git build step and the
  version grammar would sit in a crate others build from a registry, outside any checkout (clause
  1).
- **Operator tools inside `fleet-agent`, or `archive` moved into `hivevm-opamp`.** The first keeps
  tooling in the crate that runs on every managed host. The second puts file handling into the
  protocol crate, which is not its concern, since the Server never opens an artifact.
- **A separate repository for the tools, or duplicated items.** The tools' correctness is defined by
  what the Client can install, and `unix_mode_attributes` must have one definition.

## Sources / Prior art

- The record this one was cut from on 2026-12-20, and the six-, eight- and nine-crate records before
  it, with their sources. They stand in the history of `docs/adr/`.
- The read-only surveys of the Server, the Client and the shared crates, run on 2026-12-12 at
  `0eb35bee7`, with their counts spot-checked:
  - the edges `platform`→`supervisor::process` and `service::manager`→`cli`;
  - the call from `stores/postgres/agent_page.rs` into `fleet::placement`;
  - the three `create_private_dir`.
- `crates.io`'s index, queried on 2026-12-09: no crate named `opamp` was registered, so no registry
  user held a version of the protocol crate.
- The human's choices of 2026-12-12, and Q-8 of [`docs/SPECIFICATION.md`](../SPECIFICATION.md).
- The Cargo book, *The Manifest Format*, on `package.name` and the `[lib] name` derived from it;
  crates.io's policy that names are first come, first served. Whether the `hivevm-` names are free
  was not checked.
- `thiserror` 2.0, already in `Cargo.lock`.

## Consequences

- This record serves Q-8 of [`docs/SPECIFICATION.md`](../SPECIFICATION.md).
- Positive: `hivevm-opamp`, `hivevm-transport`, `hivevm-tls` and `hivevm-pki` are each usable on
  their own. A Rust user gets the hardened listener, its pace floors and a bounded WebSocket connect
  without OpAMP, and a TLS 1.3 provider with ML-DSA-65 and the hybrid group without either. Another
  project can take any library from the registry without a name of this one.
- Positive: the ML-DSA-65 key code and its verification stand once, in `hivevm_pki::ml_dsa`, which
  `hivevm-tls`'s `ml_dsa` calls. The Client links no issuing code (Q-3).
- Positive: one lockfile and one toolchain still hold, and both ends share `hivevm-opamp`,
  `hivevm-opamp-connect`, `hivevm-transport` and `hivevm-tls`, so they cannot drift on the wire
  types, the Baseline's fixed strings, the gzip rule, the TLS floor, the bounds of a connection, or
  the communication around them.
- Positive: a test decides which crate may name which; review judges whether a library holds one
  concern.
- Negative / trade-offs: the rename touched every import in the workspace once: `Cargo.toml`,
  `deny.toml` and `fuzz/Cargo.toml`, the crate lists of `scripts/check-client-platform.sh`,
  `scripts/host/github/check-build-hardening.sh`, `scripts/sensor-changelog.sh` and
  `.github/workflows/release.yml`, `dependency_direction.rs`, and every ADR that names a moved path.
- Negative / trade-offs: the rustdoc of the libraries loses its citations. Sentences that cite an
  ADR become `//` comments or go. A reader of the code still finds the record through the tests'
  `Verifies:` markers.
- Negative / trade-offs: about fifty public signatures changed to typed errors. Each program maps
  the error to its own wording, and appends the causes a library leaves to `source()` (clause 11).
- Negative / trade-offs: a release publishes every library at the application's version, even when
  it did not change. A breaking change of a library rides a minor version of the application while
  it is below 1.0. Once the maintainer decides, seven crates go to the registry in order.
- Negative / trade-offs: Q-1 to Q-3 are unchanged. The same code compiles under new names, with the
  same features and dependencies. `thiserror` becomes a direct dependency of the libraries.
- Negative / trade-offs: a crate split or rename leaves records that name the old paths until a
  normalization restates them, and clause 10 governs meanwhile.
- Negative / trade-offs: the integration branches under `feat/` move their imports and paths by the
  map in the Context, and by the maps of the normalizations, when they are next rebased.
- Follow-ups, by topic:
  - an ADR on the layering inside the application crates;
  - one ticket per later library;
  - the first `cargo publish` of each library;
  - the CSR flow in `hivevm-opamp` or `hivevm-pki` if a second user wants it.

## Enforcement

The commands that build, test and lint the workspace are
[DEV-programs-on-tokio-and-axum §4](DEV-programs-on-tokio-and-axum.md)'s, and the test runner is
[DEV-tests-nextest-events-chromium](DEV-tests-nextest-events-chromium.md)'s. This record names the
sensors of the crates and their dependencies.

The tests below carry `Verifies: DEV-crates-cut-by-concern`.

- [`scripts/check-rust.sh`](../../scripts/check-rust.sh) fails when the normal dependency graph of
  `fleet-agent` alone turns on `issue` of `hivevm-pki` (clause 7).
- `crates/hivevm-opamp/src/lib.rs` `the_crate_version_is_the_baselines` fails when the crate's
  `MAJOR.MINOR` and `hivevm_opamp::BASELINE` disagree (clause 1).
- `cargo publish --dry-run` of `hivevm-pki`, `hivevm-tls`, `hivevm-transport`, `hivevm-opamp` and
  `hivevm-opamp-connect` together builds them from the packaged sources outside any checkout (clause
  1 and [DEV-communication-in-shared-libraries §1](DEV-communication-in-shared-libraries.md)).
- `crates/fleet-core/tests/dependency_direction.rs` holds clauses 8 and 9:
  - `each_crate_names_only_the_workspace_crates_below_it` reads the dependency tables of every
    manifest. It fails naming the crate and the dependency clause 8 does not allow.
  - The same test fails when a crate re-exports an item of `hivevm-tls`, `hivevm-pki` or
    `hivevm-transport`.
  - `the_neutral_crates_name_nothing_of_this_project` reads the shipped code of `hivevm-tls`,
    `hivevm-pki` and `hivevm-transport`. It fails on a `urn:opamp-fleet:` URI, the product's name,
    or a path into another workspace crate but each other, a path into `hivevm-opamp` or
    `hivevm-opamp-connect` included.
- Tests in `crates/fleet-core/tests/dependency_direction.rs` hold the libraries cut by concern. The
  libraries are the workspace's `hivevm-*` crates:
  - **The list of libraries.** `every_crate_is_a_library_or_an_application_crate` fails on a crate
    of the workspace that is neither a library named `hivevm-*` with `publish = true` nor one of
    `fleet-core`, `fleet-server`, `fleet-server-ha`, `fleet-agent` and `fleet-tools` with
    `publish = false` (clauses 1, 2 and 3).
  - **The versions.** The same test fails on a library but `hivevm-opamp` that does not take
    `version.workspace = true` (clause 1).
  - **The direction.** `each_crate_names_only_the_workspace_crates_below_it` holds the edges of
    clause 8.
  - **The neutral surface.** `a_library_documents_itself_without_this_project` reads each doc
    comment of a library's shipped code and each line of its `README.md`. It fails on one that names
    an identifier of the record, a link into `docs/`, `opamp-fleet`, `server.toml` or
    `supervisor.toml`. A `//` comment may cite the record (clause 9).
  - **The error types.** `a_library_returns_errors_of_its_own_types` fails on a `pub fn` of a
    library whose error is a `String`, a `Box<dyn …>` or `std::io::Error` (clause 11).
  - **The causes.** `a_library_error_leaves_its_cause_to_the_source` fails on a message of a
    library's error that prints a field marked `#[source]` or `#[from]`, or one named `source`
    (clause 11).
  - **The claims.** `a_crate_claims_every_library_error_that_leaves_a_cause` fails on a public error
    of a library that leaves its cause to `source()`, is compiled into `fleet-core` or a program,
    and is claimed by none of that crate's `leaves_cause` functions, which take in `fleet-core`'s
    where they call it (clause 11). No test sees the type at a site that formats an error, so review
    judges that each program prints a library's error through its `with_causes`.
  - **The re-exports.** `a_library_reexports_no_dependency` fails on a `pub use` of a dependency's
    crate in a library (clause 8).
  - Five tests show that each check fails:
    - `the_crate_list_check_finds_each_fault`;
    - `the_surface_checks_find_a_citation_and_a_foreign_error`;
    - `the_reexport_check_finds_a_dependency`;
    - `the_message_check_finds_a_printed_source`;
    - `the_claim_check_finds_an_unclaimed_library_error`.
- The workspace manifest lists the members (clause 2). Cargo refuses a dependency cycle, so
  `fleet-agent` cannot come to depend on `fleet-tools` (clause 6).
-
  [`scripts/host/github/check-build-hardening.sh`](../../scripts/host/github/check-build-hardening.sh)
  fails when `rust-toolchain.toml` pins no exact compiler version (clause 2). It holds every crate
  root to `#![forbid(unsafe_code)]` but these, which hold documented unsafe:
  - `hivevm-nofollow`, whose `*at` system calls go through `libc`;
  - `fleet-agent`'s library and its binaries;
  - the binaries of the two Server programs.

  Its self-test
  [`scripts/host/github/test-check-build-hardening.sh`](../../scripts/host/github/test-check-build-hardening.sh)
  carries the marker.
- `crates/fleet-core/tests/pkcs11_written_once.rs`
  `every_user_of_a_token_calls_the_primitives_of_the_core_and_restates_none` fails when a token user
  restates a primitive of `fleet-core`'s `pkcs11` (clauses 3 and 5).
- These tests hold clause 4:
  - `crates/hivevm-opamp/src/attributes.rs` `an_empty_string_is_not_a_value`;
  - `crates/hivevm-opamp/src/endpoint.rs` `a_gzip_bomb_buys_no_more_memory_than_a_plain_body_would`,
    `what_is_not_gzip_under_a_gzip_header_is_refused` and
    `an_encoding_this_endpoint_does_not_implement_names_itself`.
- `crates/fleet-tools/tests/depends_on_neither_end.rs` holds clause 6:
  - `the_operator_tool_depends_on_neither_end` reads `crates/fleet-tools/Cargo.toml`. It fails when
    `[dependencies]` or a target-specific dependency table names `fleet-agent`, `fleet-server`,
    `hivevm-opamp` or `hivevm-opamp-connect`.
  - `the_operator_tool_links_neither_end` fails when a normal dependency chain on the host's
    platform brings either end into the tool.

**Not mechanically decidable:** review makes five judgements:

- whether two of the Server, the Client and the operator tool implement a piece of code identically
  (clauses 3 and 5);
- whether a library holds one concern (clause 3);
- whether an item is generic enough for `hivevm-tls` or `hivevm-pki`, or means something to this
  project and stays in `fleet-core` (clauses 7 and 9 and
  [DEV-communication-in-shared-libraries §10](DEV-communication-in-shared-libraries.md));
- whether a doc comment uses Server, Client or Gateway as this project's roles (clause 9);
- whether a session on a moved path read the ADRs of the old path (clause 10).

A test cannot tell a concern or a role from a word, so review judges both. The tests of
`dependency_direction.rs` decide which crate may name which.

No check compares the `[features]` table of `hivevm-pki` with clause 7. Review compares them. The
lint runs each feature alone
([DEV-communication-in-shared-libraries §2](DEV-communication-in-shared-libraries.md)), so a missing
dependency fails it. [`scripts/check-deny.sh`](../../scripts/check-deny.sh) holds every dependency
to `deny.toml`'s advisories, licences and sources.
