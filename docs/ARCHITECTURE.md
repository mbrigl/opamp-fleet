# Architecture — OpAMP Fleet

> The system **as it stands today**: the parts it is built from, what each is responsible for, and
> how they fit together. It holds no rule and no decision. It names the ADR behind each structural
> choice; where it disagrees with an accepted ADR, the ADR is right and this document is stale. It
> is updated in the same change as the structure it describes
> ([NUC-documents-are-fixed](adr/NUC-documents-are-fixed.md)).
>
> **Kept current by:** Markus Brigl. A document everyone may edit and nobody owns is
> the one that goes stale.
>
> **Last design revision:** 2026-12-26, due after 150 changes. The revision that took the count
> moves the date; the number is this project's to set; a sensor counts the changes outside
> `docs/` since the commit that set the date, leaves out those a closed spec covers, and says when
> the next is due
> ([NUC-design-is-revised §4](adr/NUC-design-is-revised.md)).
>
> **Last deep design revision:** 2026-12-27. A revision is light unless three revisions have
> moved the line above since this one moved, or the human asks for a deep one; a deep revision
> moves this date
> ([DEV-design-revisions-mostly-light §3](adr/DEV-design-revisions-mostly-light.md)).

## Context

What sits outside the system and what crosses its boundary. A diagram earns its place here more
than anywhere else, and none beats one that has stopped being true.

```text
 operator ── REST / bundled UI ──▶ Operator plane :4321 ─┐
                                                         │  Server (Linux): one, or several
 Client ──── OpAMP, mTLS ──────────────▶ Agent plane :4320 ─┘   │  instances, each opening one plane
   │  ▲                                                          │  or both, behind a balancer
   │  │                                                          └─▶ data_dir, or PostgreSQL with
   │  └── Gateway (a Client) ◀── OpAMP, mTLS ── other Clients        the blobs as files or in an S3
   │                                                                 bucket, which instances share:
   │                                                                 fleet state, register, audit
   │                                                                 record, artifacts by SHA-256
   ├── Supervisor Endpoint (loopback) ◀── a Collector's opampextension
   ├── Managed Processes: Collector, each wrapped kind's agent, any command — where a process
   │     account is registered, under it, started by the second service over a Unix socket or
   │     named pipe
   ├── package downloads: the Server's own origin, and no other
   ├── own-telemetry destinations: OTLP/HTTP, as the Server offers them
   └── service manager: systemd, launchd or the Windows SCM
```

- **Operators** drive the fleet through the REST API on the Operator plane, guarded by
  `[rest.auth]` beyond the loopback; the bundled UI uses the same API
  ([SEC-admission-bootstrap-ca-optional](adr/SEC-admission-bootstrap-ca-optional.md)).
- **Clients** reach the Agent plane over OpAMP — WebSocket or plain HTTP — admitted by the client
  certificate in the TLS 1.3 handshake alone
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md),
  SEC-admission-bootstrap-ca-optional). A Client in Gateway Mode carries other Clients' Agents over
  its own upstream connections and refuses what the Server revoked
  ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)).
- **Managed Processes** run on the Client's host under a Supervisor each; a Collector reports
  through its own `opampextension` to the Supervisor Endpoint, which admits only the process its
  Supervisor started ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)).
- **Package downloads** come from the Server alone: every artifact is uploaded to it, and a
  Client fetches only from its own Server's origin, or from its Gateway. What arrives is checked
  against its hash and the operator's signature
  ([PKG-signed-packages-and-delivery](adr/PKG-signed-packages-and-delivery.md)).
- **The service manager** starts the Client and restarts it after a self-update
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)).
  Where a process account is registered, it also runs the second service, which starts the Managed
  Processes under that account (CLT-service-accounts-sysusers-network).
- **Upstream**, the opamp-spec release named as the Protocol Baseline in
  [`CONFORMANCE.md`](CONFORMANCE.md) fixes the wire format.

## Building blocks

The parts the system is made of, each with one responsibility, named in the vocabulary of
[`GLOSSARY.md`](GLOSSARY.md). One level deep, deeper only where the size of a part earns it. The
golden path and the test pattern an agent copies from are named here.

Thirteen crates in one workspace
([DEV-libraries-packaged-before-published](adr/DEV-libraries-packaged-before-published.md)):

- **`hivevm-opamp`** — the OpAMP protocol without input or output, publishable on its own
  ([DEV-communication-libraries-count-senders §1](adr/DEV-communication-libraries-count-senders.md),
  [DEV-communication-libraries-count-senders §12](adr/DEV-communication-libraries-count-senders.md)).
  It has
  no feature and depends on `prost`, `uuid` and `flate2` alone: the generated types (`proto`), the
  framing of a WebSocket message behind its varint header (`frame`), and the endpoint's body rules.
  `uid` is the `InstanceUid` and `attributes` the attribute keys both sides use. `client::protocol`
  is an Agent's protocol state machine, and `client` holds the `Session` the application implements,
  with `ReportSink`, `StopSignal`, `AfterReply` and `Ended`, which a driver calls and is called
  by. The state machine logs nothing: an error the Server reported, an identity it adopted and a
  malformed one it ignored come back in `Received`, and the Client's `supervisor::agent` logs them.
  `server::protocol` holds an Agent's state on the server side, in no type of the application:
  what a report's `sequence_num` says, a `ReportFullState` owed or a restart, how a reported
  component map is taken in, the map asked for once per hash, and the `Unavailable` and
  `BadRequest` replies. It labels what the specification says apart from its own heuristics. The
  Server, the Gateway and the Supervisor Endpoint call it. The crate reads no clock, sets no
  timer, opens no socket and names neither `tokio` nor `tracing`.
- **`hivevm-opamp-connect`** — the drivers of the protocol, publishable on its own
  ([DEV-communication-libraries-count-senders §12](adr/DEV-communication-libraries-count-senders.md)).
  Behind `client`, the two transports — `client::http`, one POST per exchange, and `client::ws`, one
  connection for every Agent of the session — and `client::connection`, which builds a connection
  and its headers from a `Connection` the application fills in, with its TLS and its HTTP client
  taken from the `hivevm_tls::client::ClientTls` the `Connection` holds. The WebSocket driver ends a
  connection on which nothing arrived for one heartbeat interval: it derives the bounds from the
  heartbeat with `hivevm_opamp_connect::client::ws::silence_of` and reads its socket through
  `hivevm_transport::client::ws::Liveness`, which tells it when to ping and when to end
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)).
  Both drivers draw their reconnects and their waits after a refusal or an `Unavailable` from
  `hivevm_transport::client::Backoff`, and read a `Retry-After` with
  `hivevm_transport::response::retry_after`; the plain-HTTP driver reads its bodies within the
  message size limit with `hivevm_transport::response::read_within`. What an HTTP refusal and its
  `Retry-After` mean to a session stays in the drivers; what an `Unavailable` in a `ServerToAgent`
  means is settled by `hivevm-opamp`'s state machine. The
  WebSocket driver, the probe and `Connection::connect_websocket` open their socket with
  `hivevm_transport::client::ws::open`.
  Behind `server`, the endpoint around a `Handler`, which answers a WebSocket's pings while it
  handles a message. Its WebSocket upgrade is `hivevm-transport`'s paced upgrade: the handler's
  `on_connecting` decides between its checks and its answer, and the session loop reads the
  socket it hands over, which holds each message and write to the floor of the listener it is
  served on. The loop keeps the framing, the `1009` close, the order of handled messages and the
  outbound side, and closes in a drain only between two messages. The application serves its
  router on `hivevm-transport`'s listener.
  Both sides read their frames with `tokio-tungstenite`, through sockets `hivevm-transport` opens
  and takes over, with its one WebSocket configuration.
  The client side builds its TLS with `hivevm-tls`, and refuses plaintext off the loopback literals
  through `hivevm-transport`'s `loopback` before it connects. `hivevm-opamp`, `hivevm-tls` and
  `hivevm-transport` are the workspace crates `hivevm-opamp-connect` names. It has no `post-quantum`
  feature, and its normal graph never names `hivevm-pki`
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)).
- **`hivevm-transport`** — the connections every end shares, below any protocol, publishable on its
  own and named by nothing of this project: no URI, no product name, no workspace crate but
  `hivevm-tls`
  ([DEV-libraries-packaged-before-published §9](adr/DEV-libraries-packaged-before-published.md),
  [DEV-communication-libraries-count-senders §11](adr/DEV-communication-libraries-count-senders.md)).
  In
  every build it holds `loopback`, the rule that plaintext goes to the loopback IP literals
  `127.0.0.1` and `::1` alone: `hivevm_transport::loopback::check_url` accepts `wss://` and
  `https://` anywhere and `ws://` and `http://` only to those literals, and a host name is never
  loopback. In every build too it holds `rate`, the token buckets the Server and a Gateway count a
  sender in, on the standard library alone and with the time handed in
  ([DEV-communication-libraries-count-senders §11](adr/DEV-communication-libraries-count-senders.md)).
  A build without a feature is these two and has no dependency. The Server's
  configuration, the Client's configuration and every endpoint offered to it, the crate's own
  listener and the connection description of `hivevm-opamp-connect` all check through it. Behind
  `server`, `server::listen` is the listener every OpAMP surface is served on, the Server's two
  planes, the Gateway's downstream endpoint and the Supervisor Endpoint
  ([DEV-communication-libraries-count-senders §5](adr/DEV-communication-libraries-count-senders.md)),
  with
  its TLS from `hivevm-tls` and its bounds — among them a cap on the connections it holds and the
  new ones it takes a second, a deadline on the TLS handshake, one timeout on the time to a
  connection's first request and on an HTTP/1 request's headers, and HTTP/2's bounds on streams and
  pings — and `server::pace`, the floor every body and WebSocket message it serves is held to. The
  same floor holds what it writes: the stream wrapper of each connection times its waiting bytes and
  ends a connection below the floor
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)). A connection past the rate,
  or past the cap where the listener answers, gets one `503` with a spread `Retry-After` over
  HTTP/1.1 alone, and is closed. Past a budget of 64 such answers, it is closed on accept
  ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)). The listener draws that
  spread, and the closing instants of a spread drain, from `random`, as the backoff of `client`
  draws its jitter. It puts the peer address, the peer certificate, its floor and the set of
  upgraded sessions into every request. `server::upgrade` is the paced WebSocket upgrade a route of
  any protocol upgrades through: it checks the opening handshake as RFC 6455 asks, lets the
  application accept or refuse the connection, answers it and takes it over through hyper. Its
  `Socket` reads the frames through the reader that follows their headers, holds every data message
  to the listener's floor and asks to close with `1008` below it and with `1001` when the listener's
  drain reaches the session, and holds the writes to the write floor. After its close frame it reads
  and discards what the peer still sends, for up to a second and 4 MiB, so the peer sees the close
  rather than a reset. Every listener chooses the suite by its own order
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)). A listener holds a second,
  ML-DSA identity and presents it to a peer that names its CA
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)) where `ServerTls::rustls_config` is
  passed `hivevm-tls`'s answer that it loads ML-DSA-65; without it the identity is refused, naming
  the feature. The crate has no `post-quantum` feature
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). Behind `client` or `server`,
  `websocket` is the one configuration of every WebSocket either side opens: the receive limit and a
  read buffer of 4 KiB, sized to an Agent's messages. It is private to the crate: the opening and
  the upgrade apply it. Behind `client`, `client::backoff` is the `Backoff` every reconnect and
  every retry of the Client waits along: exponential from one second to a minute with equal jitter,
  the first wait after a lost connection drawn over 30 seconds, and a wait a server names floored at
  the next step and capped at 300 seconds
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)). The Supervisor's restarts
  of a Managed Process and the package downloads wait along it too. `client::ws` opens a WebSocket
  within one bound on the name's resolution and one on each address in turn, from a local address
  where the caller names one; it is the crate's one way to open a WebSocket. Its inputs are neutral:
  the endpoint, the headers, the connector, the message limit, the bound and the local address.
  Behind `client` too, `proxy` holds `Proxy`, the one HTTP proxy `supervisor.toml` names, with the
  grammar of its URL, its no-proxy list (`Proxy::bypassing`) and its Basic `Proxy-Authorization`
  value (`Proxy::with_basic`), held wiped on drop, and `Proxy::tunnels`, the one decision of which
  URLs go through it, where a loopback IP literal and a host the list names never do
  ([CLT-proxy-tunnel-in-fleet-transport](adr/CLT-proxy-tunnel-in-fleet-transport.md)).
  `client::https` builds every HTTPS client of the Client from `hivevm-tls`'s builder, with a custom
  `reqwest` proxy whose function is `Proxy::tunnels` for `https://` URLs alone, or with no proxy;
  `hivevm-tls`'s builder itself reads no proxy from the environment. `open_through` takes a `Proxy`
  besides: where the proxy's decision sends the endpoint through it, each address of the proxy gets
  the TCP connection, the `CONNECT` exchange of `client::tunnel` read within 8 KiB (crate-private,
  so the fuzz target `connect_answer` compiles that file by its path, Q-2), the TLS handshake and
  the upgrade within one bound, on the same TCP stream, so the socket type is the same; a proxy that
  answers anything but a `200` ends the attempt with `Connect::Tunnel`. `hivevm-opamp-connect`'s
  connection description carries the proxy, so the Client's runtime on both transports, the probe of
  an offered endpoint and the Gateway's upstream pool open through it; the Client's downloads,
  floors, own telemetry and the Gateway's fetches build their clients through `client::https` with
  it. It holds `Silence`, the ping and end bounds of a silent WebSocket, and `Liveness`, the watch
  that reads a socket within them and tells its caller when to ping and when to end;
  `hivevm-opamp-connect`'s WebSocket driver and the Gateway's upstream pool read their sockets
  through it. `client` turns on `response`, which adds `reqwest` alone. Its adapter `response` holds
  what a client reads of an HTTP response: `read_within`, a body read into memory within a limit,
  refused before it is read when its `Content-Length` states more and at the first chunk past the
  limit otherwise, with an error that says which, so that each caller words the refusal itself;
  `retry_after`, the `Retry-After` of a header map in delta-seconds; and `retry_after_seconds`, the
  reading of the value. `hivevm-opamp-connect`'s drivers, the Client's package download, the
  Gateway's fetches of the revocation list and the floors, and the operator tool read through it.
- **`hivevm-tls`** — the TLS 1.3 of every end and every HTTPS client, publishable on its own and
  named by nothing of this project: no URI, no product name, no workspace crate but `hivevm-pki`,
  and that one only behind `post-quantum`
  ([DEV-communication-libraries-count-senders §10](adr/DEV-communication-libraries-count-senders.md),
  [DEV-libraries-packaged-before-published §9](adr/DEV-libraries-packaged-before-published.md)). Its
  root
  reads PEM
  (`hivevm_tls::certificates`, `hivevm_tls::private_key`), carries an `Identity`, and builds the
  ring provider with the TLS 1.3 suites alone, 256-bit keys first, and the TLS 1.3 builders on it:
  `client_builder`, and `server_builder`, which offers no P-384 for the key exchange
  ([SEC-post-quantum-hybrid §11](adr/SEC-post-quantum-hybrid.md)). It reads no file. Behind the
  feature `client`, the adapter `client` holds `ClientTls`, which CAs a client trusts and what it
  presents, and builds every HTTPS client of the Client, the Gateway and the operator tool through
  `ClientTls::https_client`: TLS 1.3, no redirect followed, bounded by its `Timeouts`. With the
  `post-quantum` feature, `x25519_mlkem768` adds the hybrid key exchange X25519MLKEM768 in front of
  ring's groups: ML-KEM-768 from `libcrux-ml-kem`, X25519 from ring. In every build,
  `hivevm_tls::offers_x25519mlkem768` and `hivevm_tls::ml_dsa::available` answer whether the
  provider offers the hybrid and verifies and loads ML-DSA-65, and `hivevm_tls::ml_dsa::issuer_of`
  reads the issuer of a certificate; the products decide by these answers
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). With the `post-quantum` feature,
  `ml_dsa::linked` verifies ML-DSA-65 under `0x0905` beside ring's algorithms through `hivevm-pki`,
  and loads an ML-DSA-65 key and signs with it through `hivevm-pki`'s `ml_dsa`. A `ClientTls` whose
  CA file holds an ML-DSA CA names those CAs, offers `0x0905` alone and accepts only an ML-DSA
  chain, on `wss://` and on `https://` alike, since its HTTPS clients take the rustls configuration
  it builds; its exempt form (`ClientTls::exempt`) offers and accepts what it would without the
  anchor ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)).
- **`hivevm-pki`** — keys, certificate requests and certificates, publishable on its own and named
  by nothing of this project: no URI, no product name, no other workspace crate
  ([DEV-libraries-packaged-before-published §7](adr/DEV-libraries-packaged-before-published.md),
  [DEV-libraries-packaged-before-published §9](adr/DEV-libraries-packaged-before-published.md)). Its
  root is
  the
  rule of what a certificate is known by — its issuer as the hash of its name (`name_hash`), its
  serial without separators or leading zeros, and the 20-octet bound on it, with the lengths of an
  ML-DSA-65 public key and signature in every build — read with
  `x509-parser` by the adapter `read`, which also verifies a signature, checks an Ed25519
  signature over a raw public key (`read::ed25519_verifies`) and tells whether a CA (`read::Ca`)
  issued a certificate. `csr` decodes a request strictly, one PEM block and nothing
  around it, and reads a URI it asks for. A host or CA key of either kind, with its PEM, public key,
  fingerprint and signature, is the adapter `key`. Behind the feature `issue`, which only the
  Server and the operator tool turn on, the adapter `issue` holds the random serial and the clock
  skew every issued certificate gets, the shape of a leaf by its role and the authority made from a
  CA's certificate and a key the program read: the crate opens no file. Every failure is the one
  error type of the adapter `error`, a `thiserror` enum the programs map to their own wording
  ([DEV-libraries-packaged-before-published §11](adr/DEV-libraries-packaged-before-published.md)).
  As in every
  library, a variant carries its cause as its `source()` and leaves it out of its message; a
  variant with no words of its own is `#[error(transparent)]`. Behind the feature
  `pkcs12`, the adapter `pkcs12` seals a certificate and its key in a PKCS#12 file and opens one
  within a bound the caller names, with `p12-keystore`, and frames DER as a PEM block wiped on
  drop. Behind the feature `ending`, which the Server, the operator tool and the contract turn on,
  the adapter `ending` says when a certificate counts as ending, within the days ahead the caller
  hands in or the last third of a shorter life, and reads a certificate's end with `x509-parser`;
  one that does not parse is refused in the parser's words. Behind the feature `pkcs11`, which only
  the Server and the operator tool turn on, the
  adapter `pkcs11` reaches a key on a PKCS#11 token with `cryptoki`: the module's one context per
  process, the slot of a token by its label, the login, the curve P-256, a key's point and the DER
  of a token's signature, each failure a `TokenError` whose message is one line and which each
  program prefixes with the setting it read
  ([SEC-admission-bootstrap-ca-optional](adr/SEC-admission-bootstrap-ca-optional.md)). In every
  build, the
  adapter `ml_dsa` answers whether the build carries ML-DSA-65, reads an ML-DSA-65 public key and
  verifies with it, makes a signing key fresh or from its 32-byte seed, reads and builds an
  ML-DSA-65 request, and with `issue` as well makes an ML-DSA-65 CA that issues leaves;
  `ml_dsa::names` owns the `Subject` and `AltName` they take, and `ml_dsa` gives the PEM of what
  they build. Without the feature `post-quantum` it answers
  "absent", and every operation that needs ML-DSA-65 fails saying so
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). Behind the feature,
  `ml_dsa::linked`, which `ml_dsa` calls, holds the code that links `ml-dsa` and `x509-cert`.
  Through it, `read` checks that an ML-DSA CA issued
  a certificate and verifies a renewal proof's ML-DSA-65 signature
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). The Client links it
  without `issue`, and `scripts/check-rust.sh` fails a normal dependency graph of `fleet-agent`
  that turns `issue` on. `hivevm-pki` and `hivevm-tls` are the only crates whose code changes with
  `post-quantum`. The products' development dependencies turn it on in both, so the workspace is
  tested in one build, with it; `scripts/check-rust.sh` tests the two crates without it once more,
  and checks that the four programs compile without it. `dependency_direction.rs` holds the
  products to the record's *Enforcement*: no code switch on the feature, no post-quantum crate in
  a manifest, and the run-time answer passed to each check that takes `ml_dsa_65`
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)).
- **`hivevm-nofollow`** — the file operations that follow no link, publishable on its own and
  named by nothing of this project, naming no workspace crate
  ([DEV-libraries-packaged-before-published §4](adr/DEV-libraries-packaged-before-published.md),
  [CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md)): a
  directory held
  by its handle (`HeldDir`), files read within a bound into a wiped buffer and written whole by a
  rename, the reads of an administrator's file (`read_privileged` with `Named`), and
  `create_private_dir`, the one creation of an owner-only directory, which narrows an existing one
  only where the caller asks (`Existing`), and the first line of a password file, read through a
  reader the caller hands in, whose refusal is its `PasswordError` (`password`), which the Client
  and the operator tool read their password files with. The Server's file store, the Client's
  storage and the
  operator tool create their private directories through it. The Unix `*at` system calls are
  wrapped once in `hivevm_nofollow::at`, which the Client's work by directory handle calls too.
  The calls only the Client makes stay in its `platform::storage::handle`, and a test decides that
  each of the Client's `*at` calls is in one of the two.
- **`hivevm-archive`** — the unpackers of a program's archive, publishable on its own and named by
  nothing of this project, naming no workspace crate
  ([DEV-libraries-packaged-before-published §4](adr/DEV-libraries-packaged-before-published.md),
  [PKG-signed-packages-and-delivery](adr/PKG-signed-packages-and-delivery.md)): a `.tar.gz`, a
  `.7z`, encrypted with a key or not, and a `.zip`, one member or a whole tree, within bounds, and
  the 7z Unix-mode convention, in its root; the links a tree keeps, which `opamp-fleetctl` packs
  and the Client creates (`tree`), though no kind on `main` states one yet; and, behind its
  feature `pack`, which only the operator tool turns on, the packers of a `.tar.gz` and a `.7z`
  (`pack`). Its errors name no setting of this project: the Client and the tool word a missing or
  wrong key as `[packages] archive_key`.
- **`hivevm-release`** — what names a build of a program, publishable on its own and named by
  nothing of this project, naming no workspace crate
  ([DEV-libraries-packaged-before-published §4](adr/DEV-libraries-packaged-before-published.md)):
  the
  version grammar, its ordering and a release's identity (`version`,
  [OPS-each-program-stamps-its-version §9](adr/OPS-each-program-stamps-its-version.md)), which
  every program and a Plugin through the port compare versions by, and the spellings of an
  operating system and an architecture with the token a Platform is stored as (`platform`,
  [PKG-signed-packages-and-delivery](adr/PKG-signed-packages-and-delivery.md)). A refused token
  is its `TokenError`, which the Server and the operator tool print as they did before. Behind
  its feature `build`, which only a build script's table turns on, the stamp (`build::stamp`) reads
  the repository through git2 and names the build by its tag, its commit and an override, so no
  program links git2
  ([OPS-each-program-stamps-its-version §4](adr/OPS-each-program-stamps-its-version.md)). Each
  program's build script calls it, the Client's, the Server's, the highly available Server's and
  the operator tool's alike, and each program reads what it baked in through one function of its
  own, `version::current` or, for `server`, `version` in its `main`; the Server's library bakes
  none and takes the value in its `Program`
  ([OPS-each-program-stamps-its-version §5](adr/OPS-each-program-stamps-its-version.md)).
- **`fleet-protocol`** — the contract of this project beside OpAMP, what two of the Client, a
  Server and the operator tool read alike, publishable with a version of its own, from `0.1.0` on
  ([DEV-libraries-packaged-before-published §12](adr/DEV-libraries-packaged-before-published.md)).
  It opens
  no file and no connection, spawns no task, reads no clock, and may name `hivevm-pki` and
  `hivevm-release` alone of the workspace. It holds the package floors (`floors`): the two
  paths a Server and a Gateway serve them on and their bodies, which the Server writes and the
  Client and the Gateway read with a field they do not know ignored
  ([DEV-libraries-packaged-before-published §15](adr/DEV-libraries-packaged-before-published.md)).
  The
  Client's kept `package-floors.json` is a type of its own, which refuses one. It holds the
  download route (`download`): the route a Server and a Gateway serve an artifact on, the path a
  Server offers, and the `Range` and `Content-Range` of a resumed download, which the Client
  writes and reads and both serving ends answer. It holds the form of an enrolment token
  (`enrolment_token`): its prefix and its two parts, which the Server issues, in a zeroized buffer,
  and admits, and the Client reads from its token file. It holds what a certificate request
  proves: the renewal proof (`renewal`) and the bootstrap proof (`bootstrap_proof`) a CSR carries,
  read from a CSR by the adapter `csr` through `hivevm-pki`'s, whose refusal is an error of its
  own, which the Gateway tells apart by its kind and the Server prints with its causes, the URI
  that names a certificate's host and the host a certificate that names none is taken for
  (`host`), with the host a certificate names read by the adapter `host::read`. It holds where
  the Server serves the Gateways' revocation list and its body (`revocation_list`), which the
  Server writes and a Gateway reads with a field it does not know ignored. It holds the signing
  file (`signing_file`): its two formats and their fields, which `opamp-fleetctl` reads and
  writes, refusing a field it does not know, and which the Packages tab states in JavaScript, held
  to them by a Server test. It holds the statements a package signature and a floor signature
  cover (`package`)
  ([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)), and the
  check of an Ed25519 and ML-DSA-65 signature pair over them with `hivevm-pki`'s `read` and
  `ml_dsa`, in the adapter `package::pair`, in every build and with no `post-quantum` feature of
  its own ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)); a key it refuses is an
  error of its own, which each program prints with its causes. It holds the project's own
  `supervisor.*` attribute keys, which a Client states and the Server reads, and the Client's
  Agent type (`attributes`). It holds the bootstrap certificate's PKCS#12 file, whose password
  rule is core (`pkcs12`) and whose sealing and opening through `hivevm-pki`'s `pkcs12` is the
  adapter `pkcs12::file` (SEC-enrolment-bootstrap-or-token), a bootstrap identity as PEM
  (`identity`), opened from such a file by the adapter `identity::pkcs12`, which the Client's
  install and the operator tool call, and what a certificate is called (`naming`), which the Server
  and the operator tool check. It holds what `pki status` says of a certificate's end
  (`pki_status`): the days ahead an end is announced, the line each certificate is listed in and
  the exit code, over the end `hivevm-pki`'s `ending` reads and a time the program hands in, which
  the Server's and the operator tool's `pki status` and the running Server share
  ([OPS-operator-program-fleetctl](adr/OPS-operator-program-fleetctl.md)).
  The Client states its Agent type and the prefix `supervisor.` itself, held to these by a Client
  test, and the Server fills the Agent type and the attribute by which an
  Agent asks for both signatures into the page of the bundled UI as it serves it. Each has a
  fixed example under `crates/fleet-protocol/examples/`, which the crate's writer meets byte for
  byte and the ends read, and
  [`contract_spelled_once.rs`](../crates/fleet-protocol/tests/contract_spelled_once.rs) fails when a
  crate but this one spells a path, the route, the token's prefix, a URI's prefix of a host or a
  proof, a proof's statement, the revocation list's path, a signing file's format, a signature
  statement's prefix, the attribute that asks for both signatures or a `supervisor.*` key.
- **The structural tests** — the tests that read the workspace's manifests and sources run from
  `crates/fleet-protocol/tests/`: `dependency_direction.rs`, `contract_spelled_once.rs`,
  `pkcs11_written_once.rs` and `string_literals.rs`. Their readers of the sources are development
  dependencies of the contract alone. The shared crate the Server and the Client once had is gone:
  what it held went to the `hivevm-` libraries, to the contract, or to each program
  ([DEV-libraries-packaged-before-published §10 and §17](adr/DEV-libraries-packaged-before-published.md)),
  and `contract_spelled_once.rs` fails when a manifest or a source names it again.
- **Each program's error printer** — each program prints a library's error with the causes it
  leaves to `source()` through a module `error` of its own (`with_causes`), which claims the
  libraries' error types it knows; the Client and the operator tool each word an archive they
  cannot open in their own code.
- **`fleet-server`** — the Server: the fleet and its Hosts, its Configurations, labels and the
  effective description Selectors match (`labels`), packages and Deployments, the Agent plane, and
  the Operator plane, whose credential check is `credentials`. Its library starts the program too
  (`program`), so its program `server` is an entry alone.
- **`fleet-server-ha`** — the program `server-ha`, the Server on PostgreSQL and S3 with several
  instances: an entry that calls the same start, and a library with the PostgreSQL adapters in
  `stores::postgres`, the adapter of S3 in `stores::s3`, the runtime both run their clients on in
  `stores::bridge`, the lease and what follows from it in `instance`, and the opening of every store
  in `shared`. The library is there for the crate's integration tests. The crate depends on
  `fleet-server`, and no crate depends on it
  ([SRV-ha-server-own-crate](adr/SRV-ha-server-own-crate.md)). `server` refuses a configuration
  that names PostgreSQL or S3, and names this program.
- **`fleet-agent`** — the Client in all its modes, the program `supervisor`, its command-line
  surface in `cli`.
- **`fleet-tools`** — the operator tool, the one program `opamp-fleetctl`: its `package` commands
  fetch (`fetch`), pack, hash and sign package artifacts — or sign a Package's signing file from
  the UI (`signing`,
  PKG-signed-packages-and-delivery)
  — its `pki` commands make the fleet's certificates and, through
  `token`, the CA keys and the audit key on a PKCS#11 token, and `pki p12-extract` takes a pair out
  of a PKCS#12 file (OPS-operator-program-fleetctl). `pki::ml_dsa` makes the ML-DSA-65 CAs and
  server certificates through `hivevm_pki::ml_dsa`, on its `Subject` and `AltName` and as its PEM
  (SEC-post-quantum-hybrid), and `package` makes the ML-DSA-65 package key from its seed and
  signs with it there too. The crate names neither `ml-dsa` nor `x509-cert`, and no code of it
  changes with `post-quantum`: `main` passes `hivevm_pki::ml_dsa::available` to `package` and
  `pki`, which refuse every ML-DSA option where it answers "absent"
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). `gpgv` verifies an
  upstream's OpenPGP signature (OPS-operator-program-fleetctl §29); no command calls it yet.
  `fetch` reads every download within a cap, and `fetch::upstream` holds the parsers of what
  upstream sends; the crate has no library, so the fuzz targets `checksum_file` and
  `release_listing` compile that file by its path (Q-2). What it holds in memory it reads with
  `hivevm_transport::response::read_within`, and it
  names `hivevm-transport` with `response` alone, so it links no WebSocket and no server stack
  through it. It builds its HTTPS clients with `hivevm-tls` and names neither `hivevm-opamp` nor
  `hivevm-opamp-connect`. The crate
  depends on neither end: what it shares with the Client — the packers and the unpackers it reads
  each `.7z` back with, and the links a tree package keeps (`tree::KeptLink`, `tree::is_kept`) —
  it takes from `hivevm-archive` with `pack`, the PKCS#12 reader (`identity::pkcs12::open`) from
  `fleet-protocol`, and the reading of a password file (`password::read_password_file`), the
  reads of an administrator's file (`read_privileged` with `Named`) and its private directories
  from `hivevm-nofollow`.

Inside the Server and the Client the code is ports and adapters
([DEV-ports-and-adapters](adr/DEV-ports-and-adapters.md)): a **core** that holds the domain and owns
its **ports**, **adapters** that bind a port to a technology, and a **composition root** — `lib.rs`,
`main.rs`, on the Server `program`, `files` and `shared`, and on the Client `supervisor`,
`service::runtime` and `service::enrol` — that wires the two. On the Client a fourth role, the
**Plugin**, is a Supervisor kind: it names the Plugin port and nothing of the host
([CLT-plugins-act-through-the-core](adr/CLT-plugins-act-through-the-core.md)). Every module's role
is listed in [`dependency_direction.rs`](../crates/fleet-protocol/tests/dependency_direction.rs),
which fails when a core module names an adapter or a technology, when a Plugin names more than its
port, when a module has no role, when a role names no module, and when this overview names a module
with a role nowhere and the test does not exempt it.

- **Server stores** — one port per domain in the core module it serves, shaped so a database or an
  object store could implement it, and speaking in domain types, never paths
  ([SRV-state-stores-contract-pair](adr/SRV-state-stores-contract-pair.md)): `AgentStore` in
  `agent_store`, which holds each Agent's labels in its record, writes a rollout's revisions and
  assignments as one operation, answers what an assignment pins, and answers a page of the list of
  Agents (`query_page`) and the values the fleet reports (`reported_values`), with the filter, the
  order and what is derived from each record defined in the core module `listing`
  ([API-lists-paged-by-cursor](adr/API-lists-paged-by-cursor.md)), and holds the last command
  an operator gave each Agent, and where it stands, as the core module `commands` defines it;
  `ConfigBackend` under the
  `ConfigStore` in `configs`; `DeploymentBackend` under the `DeploymentStore` in `deployments`;
  `PackageBackend` and `BlobStore` (`blobs`, artifact bytes by SHA-256) under the `PackageStore` in
  `packages`, the bytes in `data_dir` or, with `[blobs] store = "s3"`, in one bucket of an
  S3-compatible store through the adapter in `s3` of `fleet-server-ha`, which bridges the
  synchronous port onto a runtime of its own (`bridge`)
  ([SRV-state-stores-contract-pair](adr/SRV-state-stores-contract-pair.md));
  `BootstrapStore` under the `BootstrapCertificates` in `bootstrap`; `EnrolmentStore` under the
  `Enrolment` in `enrolment`; `EnrolmentTokenStore` under the `EnrolmentTokens` in
  `enrolment_token`, which draws and compares its secrets through `TokenSecrets`, whose adapter is
  `trust::token_secrets::SystemSecrets`; `FloorStore` under the `PackageFloors` in `floors`, the
  floor the operator signed per Agent type
  ([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)); `LedgerStore`
  in `revocation`; `AuditStore` in `domain::audit`. The filesystem adapters are in `fs`, which also
  opens the data directory and refuses anything its layout does not name, and locks it
  (`stores::fs::lock`): the Server for its whole run, the offline commands for theirs
  ([SRV-one-server-per-data-dir](adr/SRV-one-server-per-data-dir.md)); the Agent records' is
  `stores::fs::agents`. With `[database] store = "postgres"` every port but the blob port has its
  PostgreSQL adapter in `postgres` of `fleet-server-ha` instead (`stores::postgres::agents`, with
  the query of a page in `stores::postgres::agent_page`, `configs`, `deployments`, `packages`,
  `ledger`, `bootstrap`, `enrolment`, `stores::postgres::enrolment_token`, `floors`, `audit`), each
  write one transaction; every read of several statements that must agree — the load of the
  Configurations, the Packages, the Deployments, the enrolment queue and the ledger, a page, the
  Agents' `query`, a checkpoint and `server-ha audit-verify` — reads one read-only snapshot, which
  `stores::postgres::snapshot` alone builds. `postgres` holds the connection they share — TLS 1.3 on
  *ring*, a pool on a `bridge` runtime of its own, each call bounded in time by `Database::run` and
  `run_within`, the exclusive lock of an instance that must be alone on the database, the blob lock
  a sweep, the staging cleanup and `server-ha blobs-to-s3` hold alone and an upload holds shared
  (`hold_blobs`), the leases of `stores::postgres::lease` and the notifications of
  `stores::postgres::notify` — and applies the schema embedded in `stores::postgres::schema` as
  numbered migrations. Every session-level advisory lock is a `stores::postgres::SessionLock`: a
  session of its own, a try and a wait, the unlock on drop, and the watch that says the session and
  the lock are gone, which the exclusive lock, the blob lock, the prune lock and the signer's lock
  take. `stores::postgres::import` is `server-ha migrate-to-postgres`, which copies a `data_dir`
  into the database offline, and `server-ha blobs-to-s3`, which copies the blob files into the
  bucket ([SRV-state-stores-contract-pair](adr/SRV-state-stores-contract-pair.md)).
  `config::read_secret_file` is the one reader of the password, PIN and secret files the PostgreSQL,
  S3 and PKCS#11 adapters name. The core's constructors take the ports — `AppState::with_stores`,
  `PackageStore::with_backend`, `PackageOffering::with_deployments`, `BootstrapCertificates::open`,
  `Enrolment::open_on`. `RecordStores` is a trait with one method for each port of the records,
  which `AppState::on`, `PackageOffering::on` and `BootstrapCertificates::on` take. `FileRecords` in
  `lib.rs` answers it with the filesystem adapters, and `Records` in `shared` of `fleet-server-ha`
  with those `[database]` chooses; `shared::open_packages` there wires the artifacts by `[blobs]`.
  `lib.rs` also wires the filesystem adapters in `AppState::new`, `PackageStore::open`,
  `PackageOffering::new` and `BootstrapCertificates::on_disk`. `migrate` is the one module that
  reads the layout of an older Server, for `server migrate`, and nothing in the running Server calls
  it.
- **The golden path** — a Server store: the port `FloorStore` in the core module `floors`, its
  filesystem adapter in `stores::fs::floors`, its PostgreSQL adapter in `stores::postgres::floors`
  of `fleet-server-ha`, and the one `contract` test there that runs on both stores. A new store
  copies its shape and its test ([DEV-ports-and-adapters](adr/DEV-ports-and-adapters.md),
  [SRV-state-stores-contract-pair](adr/SRV-state-stores-contract-pair.md)).
- **Server instances** — on PostgreSQL every Server is an instance, and several share one database
  and one bucket ([SRV-instances-share-one-database](adr/SRV-instances-share-one-database.md)). Each
  opens the planes `planes` names, both by default and always both where it must be alone; every
  instance reads and checks the whole configuration
  ([SRV-instances-share-one-database](adr/SRV-instances-share-one-database.md)). `instance` of
  `fleet-server-ha` takes a lease, a row of `stores::postgres::lease`, before any listener it opens,
  and renews it; the planes it opens are closed while it cannot prove it. The lease records
  those planes, and each take and renewal warns once of a plane no live lease serves. Each lease it
  takes checks the schema under the migrations' lock and records the instance's release
  and its `[audit] key_label`, refused while a live lease names another label, and a
  migration refuses while a live lease is of a release older than the schema it leaves needs, so two
  consecutive versions run side by side. A change that concerns a live session is one `NOTIFY` of
  `stores::postgres::notify`, sent in the transaction that commits it, or right after the commit for
  a binding and a Host row that widen trust and for a Client Agent first arrived over a Gateway's
  Host, which the write of its record finds against the row it replaces; each instance listens on a
  connection of its own, reads its caches again rather than patching them, and counts a missed
  notification, or one of a kind it does not know, as every notification. The kinds are one type of
  the core, `domain::changed::Changed`: `stores::postgres::notify` names the one the wire carries,
  and `instance::follow` maps each to what it reads again (`Due`), both by a `match` that does not
  compile without every kind. `follow` folds each notification into one `Due` as it is heard,
  bounded by the fleet. It answers what it heard meanwhile with one read, tries a failed read again
  with back-off, and at every renewal reads the ledger again where the revocation list's version
  moved. A call whose answer was lost has its notifications heard once more
  (`stores::postgres::notify::Unsure`). `instance` also runs the presence batches and the retry of
  the unmarks. The `instance` of `fleet-server` is what every Server uses: it serves the planes,
  each answer gated by the lease where there is one (`instance::serve`), tries the restarts kept
  for it again, and names the instance in the log. `fleet` holds only the Agents whose connections
  the instance carries: the holder of an Agent is its row's instance, the newest connection takes it
  in one transaction on its row, which raises the row's count of takes and announces the take where
  it replaced another holder, and an instance writes the presence of what it carries in batches. The
  contexts of `fleet` are ranked, and each names only those below it, while all share the one state
  ([SRV-groups-ranked-stores-behind-ports](adr/SRV-groups-ranked-stores-behind-ports.md)).
  From the bottom:
  1. The module root of `fleet` keeps the state and the types of its parts (among them `Kept`, what
     an instance keeps of each Agent beside its record, which a forget drops and a re-key moves as
     one), the state's limits, the lease, the audit helpers, the capabilities the Server declares,
     the staleness rule, and the types the contexts share, with the tests of staleness, of the host
     a register derives, and of label inheritance. It also keeps what `approval` and `session` both
     build a report's answer from: the end a report answers with, and `compose_settings_offer`,
     which composes one connection settings offer message with its hash; `session` builds the offer.
     It names no context but in its own `pub use` lines.
  2. How the Agents of one Client are placed under its Client Agent
     ([SRV-fleet-record-agents-hosts §19](adr/SRV-fleet-record-agents-hosts.md)) is the core module
     `fleet::placement`, behind the same `AppState` entry points: the rule for one group, which the
     fleet in memory and a page `stores::postgres::agent_page` reads share; the index of the groups
     this instance holds members of; whether the Client Agents of a group another instance carries
     are read under the fleet lock or before it (`Elsewhere`); and the placing again after a notice
     or a catch-up. Since each ends by placing the Agents, the construction of the state, the arming
     of the host register and the reads of the fleet from a shared store stand here too.
  3. What one instance holds of the Agents — the take and the release, the presence it writes, the
     re-keys whose answer was lost, the restarts kept for retry, the take-up of what other instances
     announced of the Agents a notice names, the catch-up after a missed notification (`catch_up`:
     one read of the records and one of the holders of every Agent held, from which each kind of
     kept state and every group is taken up), and the per-Agent locks — is the core module
     `fleet::ownership`, behind the same `AppState` entry points. It also takes labels into a held
     record, notes the end of a forgotten Agent's session, and keeps the persist path that writes a
     record when its durable content changed, which `approval` and `session` call.
  4. Packages in the fleet — the Package Sets, their entries and signatures, the upload limit, the
     offer of a Package to an Agent and of an artifact to a Host, and the Packages a Deployment
     holds ([PKG-signed-packages-and-delivery](adr/PKG-signed-packages-and-delivery.md)), and the
     act that uninstalls a Package from a Deployment by its agent type, with the end of the removals
     a press pinned once a Package of that type is put back
     ([PKG-uninstall-explicit-until-put-back](adr/PKG-uninstall-explicit-until-put-back.md)) — are
     the core module `fleet::delivery`, behind the same `AppState` entry points.
  5. Configurations, Deployments and rollouts — the catalogue of Configurations, what a Deployment
     releases, the rollout acts that assign it, what waits for an Agent's next press and the types
     the views show of it and of a Deployment's reach, labels, and the restart an operator requests
     ([SRV-deployments-and-pinned-rollouts](adr/SRV-deployments-and-pinned-rollouts.md)) — are the
     core module `fleet::rollout`, behind the same `AppState` entry points.
  6. The views of the fleet — the Agents each Host carries, the view of an Agent and of the whole
     fleet, and the list of Agents a page at a time
     ([API-lists-paged-by-cursor](adr/API-lists-paged-by-cursor.md)) — are the core module
     `fleet::views`, behind the same `AppState` entry points.
  7. Enrolment and certificates — the approval of an enrolment and its take-back, the answer an
     enrolling Agent is given, the issuing and renewal of a host certificate with the records of
     what was issued and signed, the mark of a host as a Gateway, which places every Agent again,
     and the answers a refused report gets, which `session` uses too
     ([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)) —
     are the core module `fleet::approval`, behind the same `AppState` entry points.
  8. The round of an Agent's report — a report processed under the Agent's lock, its record
     created, taken or settled, the reply and the connection settings it is offered, a goodbye and a
     forget — is the core module `fleet::session`, behind the same `AppState` entry points. What
     the protocol decides of a report in that round is `hivevm_opamp::server::protocol`'s.

  The test helpers the contexts share are the test-only `fleet::fixtures`, which has no rank. The
  tests of the fleet that open a database stand in `fleet-server-ha` and take these helpers
  and the cases of a contract pair through the feature `testing` of `fleet-server`,
  which only development dependencies turn on
  ([SRV-ha-server-own-crate](adr/SRV-ha-server-own-crate.md)). Each context imports by name what it
  takes from the root, from its siblings and from the crate; `clippy::wildcard_imports`, denied in
  `fleet`, refuses a glob import in its production code.
- **Server groups** — the modules of `fleet-server` stand in groups by concern, each reached through
  the modules its root declares, and each naming only the groups ranked below it
  ([SRV-groups-ranked-stores-behind-ports](adr/SRV-groups-ranked-stores-behind-ports.md)).
  From the bottom:
  `domain`, the values and ports without a plane, among them the ports of time in `domain::time` and
  the lease's proof in `domain::lease`; `trust`, admission, certificates and revocation, with the
  signing ports in `trust::signing` and the libraries' errors printed with their causes in
  `trust::error`; `fleet`, the OpAMP delivery with its ranked contexts; `stores`,
  the adapters of the storage ports and the audit record; `listeners`, how a plane is served;
  `agent_plane` and `operator_plane`, each plane's endpoints with its use cases, which never name
  each other. The crate root holds the composition: `lib.rs`, `main.rs`, `os`, `program`, `files`,
  `instance`, `config`, `migrate` and `clock`. `program` is the start of the Server and its
  commands, for both programs; it is handed a `Program`, which opens the `Stores` the configuration
  names and adds commands of its own. `files` is what `server` hands it, the stores under
  `data_dir`; `shared` of `fleet-server-ha` is what `server-ha` hands it, every store, and with
  PostgreSQL the lease, the notices and the presence. `os` holds the `unsafe` calls on the operating
  system, which the library forbids: `main.rs` of each program compiles that one file
  ([SRV-ha-server-own-crate](adr/SRV-ha-server-own-crate.md)). A section of the configuration lives
  in the group that reads it, in its `sections` module (`trust::sections`, `stores::sections`,
  `listeners::sections`, `operator_plane::sections`), and `config` composes them; the instance's
  open planes are `domain::lease`'s. Only the crate root and `stores` itself name `stores`: every
  other group reaches the Server's storage through the core's ports, and the crate root chooses the
  adapters behind them
  ([SRV-groups-ranked-stores-behind-ports](adr/SRV-groups-ranked-stores-behind-ports.md)).
- **Server use cases** — each plane reaches the core through one use-case module
  ([SRV-groups-ranked-stores-behind-ports](adr/SRV-groups-ranked-stores-behind-ports.md)).
  `transport`, the Agent plane's endpoints, carries the protocol and calls
  `agent_plane::agent_cases::AgentCases`, whose methods are the plane's operations: admission, a
  report, a certificate request, an enrolment, a download, and the Gateways' read of the revocation
  list. `api`, the REST API and the bundled UI, calls
  `operator_plane::operator_cases::OperatorCases`, whose methods are every read and change of the
  Operator plane, with the guard of `[rest.auth]` (`OperatorAuth`) and the record of each act.
  Neither endpoint module names the other plane's modules or a type of the core that holds state;
  the core's values cross unchanged, and the plain answers and the peer's address both endpoints use
  are `answers`. `lib.rs` builds each module over one core, and `program` builds only those of the
  planes the instance opens, so an instance without the Agent plane carries no Agent and writes no
  presence ([SRV-instances-share-one-database](adr/SRV-instances-share-one-database.md)). They are
  adapters in the table, since they read certificates and credentials through adapters, and
  [`dependency_direction.rs`](../crates/fleet-protocol/tests/dependency_direction.rs) also lists
  what each plane's modules name of the other.
- **Server listeners** — `tls` reads the `[tls]`, `[rest.tls]` and `[enrolment]` files into the
  material each plane serves with — the Agent plane requiring a client certificate in the handshake,
  the Operator plane asking for none and serving `[rest.tls]`'s certificate when the section is
  present ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)), and
  the enrolment listener serving the Agent plane's certificate and asking for no client certificate
  ([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)) — and tells a
  member's certificate, one a CA of `client_ca_file` issued directly, from a bootstrap one; without
  `[enrolment] bootstrap_ca_file` there is no bootstrap one, and any other fails admission
  ([SEC-admission-bootstrap-ca-optional](adr/SEC-admission-bootstrap-ca-optional.md)). The enrolment
  listener is a third listener of an instance that opens the Agent plane, at `[enrolment]
  token_listen`, and opens no plane of its own. Where `hivevm-tls` answers that it loads ML-DSA-65,
  the Agent plane also serves the ML-DSA chain of `[tls] cert_file_ml_dsa` beside the classical one,
  and `client_ca_file` may hold the ML-DSA client CA, told apart by its OID
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)); `tls` and the start take
  that answer as a parameter, so a build without it refuses the `_ml_dsa` keys and tells no CA
  apart; so does `ca`, which then reads no request as ML-DSA by its OID
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). `tls` reads the files of both
  planes on every instance, whichever it opens. An instance binds and serves the planes it opens and
  no other, and `listen` serves them on one handle with one drain and a connection cap each
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)).
  `listeners::listen::stalled_writes` records each connection a plane's listener cuts below the
  write floor as `write.stalled` in the audit record
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)). `instance::serve` wires
  it to each plane under that plane's own name. `pki` is `server pki status` and the running
  Server's warnings before a certificate it depends on ends, every CA of a CA bundle read
  (OPS-operator-program-fleetctl).
- **Server admission** — `agent_plane::agent_cases::Admission` requires the client certificate on
  every request to `/v1/opamp` and reads no `Authorization` header, admits a bootstrap certificate
  only while the enrolment window is open, and guards the package download with the same
  certificate. Behind the same admission it serves a Gateway its revocation list on
  `/v1/gateway/revocations` and every member the floors on `/v1/package-floors`
  ([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)), and those
  signed with both keys on `/v1/package-floors/ml-dsa-65`
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). On the enrolment listener,
  `agent_plane::transport::enrolment_router` serves `/v1/opamp` alone, and `AgentCases::admit_token`
  reads the `Authorization: Bearer` token before any body, then the window; the CSR of an admitted
  request is filed as an enrolment connection's is, under the token as its requester, and counts
  toward the token's `max_hosts` in the same step
  ([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)). Three core modules
  hold the state behind it: `enrolment`, the operator-opened window, the queue of requests an
  operator approves or rejects through `operator_cases`, each requested by a bootstrap certificate
  or a token, and the rejected keys, refused beyond the window; `enrolment_token`, the tokens the
  operator issues, lists and deletes; and `throttle`, the per-address back-off after repeated
  failures, which both planes and the enrolment listener use
  ([SEC-admission-bootstrap-ca-optional](adr/SEC-admission-bootstrap-ca-optional.md)). `revocation`
  holds the register of issued certificates, the revocation list and the Hosts — each with the
  subject values of its certificate, its Gateway mark and the Agents bound to it — behind the
  `LedgerStore` port
  ([SEC-admission-bootstrap-ca-optional](adr/SEC-admission-bootstrap-ca-optional.md),
  [SRV-fleet-record-agents-hosts](adr/SRV-fleet-record-agents-hosts.md)). `agent_rate` holds the
  token buckets that bound how often an admitted host, an Agent behind a marked Gateway, and the
  Gateway as a whole are heard, in the bounded tables of `hivevm_transport::rate`; `agent_cases`
  takes a
  token for each message before anything else is done with it and for each download in its guard
  ([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)).
- **Audit record** — `audit` is the port every security decision is recorded through; `audit_log`
  chains the entries by hash and `stores::fs::FsAuditStore` keeps them under `data_dir/audit/`
  ([SEC-audit-records-chained](adr/SEC-audit-records-chained.md)). The ports and the rules behind
  `audit` are the core's, in its submodules, which `domain::audit` re-exports
  ([SRV-groups-ranked-stores-behind-ports](adr/SRV-groups-ranked-stores-behind-ports.md)):
  `domain::audit::chain` the link of the chain, the hash and the genesis of a line, the read once
  more of a record that breaks while a running Server writes it, and the check of the entry that
  closes a torn end;
  `domain::audit::store` the store's port `AuditStore` and the limits a store of files rotates by;
  `domain::audit::line` the line an entry is written as, its hash, and how a line names the lease
  its decision was taken under; `domain::audit::chains` which chain the next line goes into under a
  lease, where a chain goes on from, which lines of a batch had landed, and the entries that open,
  close and resume a chain; `domain::audit::refusals` the refusals counted rather than written and
  the share of the channel they may take; `domain::audit::walk` what `verify` and `ChainWalk` find a
  chain to hold; `domain::audit::checkpoint` a checkpoint's entry, its digest, the reading of its
  line and the port `CheckpointSource`; `domain::audit::check` the check of a record against its
  checkpoints, `Check`, with the port `CheckpointKey` its signatures are checked through.
  `audit_log` is the writer that runs them: its thread, its channel and the signing thread, deciding
  none of the rules itself. Its close ends the signing and waits for the signing thread within the
  close's timeout, so no thread is still in the token's module as the process exits. `program`
  ends the record through one function, `close_record`, at the shutdown and at a start that fails
  after the record began. An act a restore repeats by its entry — a
  revocation, a Gateway mark, a floor set, a rejection, the window closed — holds a place in the
  writer's channel first, an `domain::audit::Permit`, and writes the entry into it once it has run.
  On PostgreSQL `stores::postgres::audit::PgAuditStore` keeps one chain per lease; the lease's take
  opens it and closes the chains of the lapsed leases it removes, as each renewal does, and an
  orderly shutdown closes the instance's own
  ([SEC-audit-records-chained](adr/SEC-audit-records-chained.md)). Each entry names the lease its
  decision was taken under (`taken_under`), and on PostgreSQL the writer keeps a batch whose write
  failed and tries it again first ([SEC-audit-records-chained](adr/SEC-audit-records-chained.md)).
  `stores::postgres::audit_prune` bounds it by `[audit] retain_days`: the task `shared` starts with
  its `prune_daily` prunes at startup and once a day, the instance's own chain always and the closed
  chains while it holds the prune's advisory lock, recording each `audit.pruned` through the
  instance's writer and waiting for it before it deletes, in rounds of a bounded number of entries,
  every chain of one round in one transaction
  ([SRV-state-stores-contract-pair §12](adr/SRV-state-stores-contract-pair.md)). With
  `[audit.export]`, `audit_export` sends every
  line a store has accepted, the writer's and those a lease's transaction writes, as an OTLP log
  record to the receiver it names: a queue of its own, a thread that sends through
  `opentelemetry-otlp` over the TLS 1.3 *ring* client and tries again until the receiver takes a
  batch, and the count of what the full queue dropped written back as `audit.export_dropped`
  ([SEC-audit-records-chained §15](adr/SEC-audit-records-chained.md)). With `[audit] key_label`, the
  writer signs a checkpoint of every chain's head at its start, each minute and at the shutdown's
  close. `trust::signing` owns the signer port `CheckpointSigner`, which the token key of `pkcs11`
  implements, and `domain::audit` the port `CheckpointSource`, which answers the newest checkpoint
  and the heads to name: `stores::checkpoint::OneChain` on the filesystem store, and
  `stores::postgres::checkpoint::Checkpoints` on PostgreSQL, which elects the signer by a
  session-level advisory lock on a connection of its own. A thread `audit-sign` reads the heads and
  asks the token, while the writer places the checkpoint and waits up to 2 seconds for its
  signature. `AuditStore::append_checkpoint` writes it alone; on PostgreSQL it is written under a
  unique index and the compare-and-set of the head row of migration 17. `domain::audit::Check`,
  with the check of a signature by the audit key in `stores::checkpoint::AuditKey`, the adapter of
  `CheckpointKey`, is what `server audit-verify --audit-key` runs over either store
  ([SEC-audit-records-chained](adr/SEC-audit-records-chained.md)). On the filesystem store,
  `stores::fs::audit::verify_in` takes no lock and reads a record that breaks once more before it
  reports the break, since a running Server may be writing its last line or deleting old files.
- **Server ports beyond storage** — `trust::signing` owns `CertificateSigner`, which the local CA in
  `ca` implements for the CSR flow and the renewal proof (SEC-admission-bootstrap-ca-optional), and
  the `UseCase` each signature names. The port also answers the `KeyKind` of a request's key and of
  a client CA by its issuer. With them `fleet::approval` decides whether a request for an ML-DSA-65
  key, which `ca` signs with the ML-DSA client CA where `hivevm-tls` answers that the build carries
  ML-DSA-65, is a renewal or a move a Host makes at once
  ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)).
  A CA key in `ca` is a key file or a key on the PKCS#11 token of `pkcs11`, which signs through
  `rcgen`'s `SigningKey` from a pool of four sessions, one `cryptoki` context per module in the
  process, and holds a place in the audit record before it signs
  (SEC-admission-bootstrap-ca-optional);
  `opamp-fleetctl`'s `token` makes the keys on it. `domain::time` owns
  `Clock`, which `clock::SystemClock` implements. It owns `Elapsed` too, the time that has passed
  as a lease and a sweep measure it: `PackageStore::with_backend` takes it, and `Lease::take_as` in
  `instance` of `fleet-server-ha`. `clock::Elapsed::monotonic` is the adapter on
  `std::time::Instant`, and `os::since_boot` is `CLOCK_BOOTTIME`, which counts a suspend of the
  host, on Linux
  ([SRV-instances-share-one-database §3](adr/SRV-instances-share-one-database.md)).
  The `[connection_offer]` and `[telemetry_offer]` sections become the fleet's offers in
  `config`.
- **Server configuration** — `config` builds one TOML document from the defaults, `server.toml`
  when one is read, and the `FLEET_SERVER__…` variables over it, and deserializes it once, so the
  environment is checked as strictly as the file; `config::server_variables` reads the
  `FLEET_SERVER__…` variables of the process, and `program` hands them in
  ([SRV-configuration-toml-and-environment](adr/SRV-configuration-toml-and-environment.md)).
- **REST views** — what the REST API reads and returns is shaped in `api`, which derives its OpenAPI
  schema ([SRV-configurations-compose-one-map](adr/SRV-configurations-compose-one-map.md)); the
  core's types — among them the fleet view `AgentView` — carry no schema, and `api` converts them.
  `api` holds the router, the OpenAPI document and the guard, and one module per resource holds
  its routes and their bodies: `operator_plane::api::agents`, `operator_plane::api::configurations`,
  `operator_plane::api::packages` with the floors, `operator_plane::api::deployments`,
  `operator_plane::api::enrolment` with the bootstrap certificates and tokens, and
  `operator_plane::api::hosts` with the certificates and revocations.
  `operator_plane::api::paging` reads `limit` and `cursor`, encodes the opaque cursor, and writes
  `X-Total-Count` and the `Link` of the four lists that page. The bundled UI is one page,
  `static/index.html`, with one stylesheet, `static/ui.css`, and the vendored Shiki that colours an
  Agent's effective configuration, `static/shiki.js`
  ([SRV-ui-colours-with-shiki](adr/SRV-ui-colours-with-shiki.md)); `api` embeds and serves them from
  the Operator plane's own origin. Its JavaScript is tested in headless Chromium against the real
  Operator plane: the test files `ui_packages.rs` and `ui_agents.rs` drive it through the helper
  `tests/browser/mod.rs`, and `browser_setup.rs` holds the helper and the Dev Container to
  [DEV-tests-nextest-sensor-chromium](adr/DEV-tests-nextest-sensor-chromium.md). A new test of
  the UI copies `ui_agents.rs`. The unit tests of `operator_plane::api::ui_contrast` read the
  colours of `ui.css`, light and dark, and compute the contrast of each text, and of the focus
  ring, on the surface it is drawn on.
- **Client supervision** — `supervisor::port` is the Plugin port, plain data and asynchronous
  calls: a Plugin states its manifest and makes an instance per Supervisor, an event handler that
  acts only through the host functions it is handed
  ([CLT-plugins-act-through-the-core](adr/CLT-plugins-act-through-the-core.md)). The Plugins
  are the two Supervisors this project brings, the Collector's in `supervisor::collector` and the
  example Custom Supervisor in `supervisor::command`. `supervisor::host` is the core's side of
  that port, an adapter: it feeds an instance its inputs one at a time, answers what the instance
  leaves unanswered, and carries out each host function over the process runner, the files in
  the Supervisor's own roots through `supervisor::host::files` and the timers through
  `supervisor::host::timers`. `supervisor::ports` holds the commands and events between the core
  and a Supervisor's adapter task and the registry's port, and `shutdown` the handle every task
  stops on. How a `[[supervisor]]` block is
  read — its plugin, program, Agent type and timings — is `supervisor::block`, and what a
  Server-delivered block may bring is `supervisor::delivered`; the registry of Plugins stays in
  `supervisor`, which knows the kinds and hands them to both, and which hands `delivered` the
  Supervisors' root as an absolute path too. When a failed process is started again or held is
  `supervisor::restart`'s decision; the runner reads the clock and starts it. Who starts the
  program is the runner's `Spawner`: the Client itself, or the second service of
  [CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md),
  `supervisor run --agents`, through `supervisor::channel`, which holds the private protocol, the
  service and the Client's end of its socket — on Windows of its named pipe, in
  `supervisor::channel::windows`, which runs each program in a job object. The Windows system
  calls neither the standard library nor a dependency offers — the SIDs, the pipe's security
  descriptor and its two ends' identities, the job objects — are declared in `platform::win32`. The
  registry starts every Supervisor's host on the one `Spawner`
  of the run, which `service::runtime` chooses once from the Client's command line — the unit
  or plist `service install --process-account` writes names the second service's socket there —
  and hands `build_engine`. The Engine keeps that registry behind the port `PluginRegistry` of
  `supervisor::ports`, so a Supervisor a Supervisor-set apply starts later starts its program
  the same way, and a Supervisor it purges has the same `Spawner` remove first what its
  programs wrote under their own account, in the directory the purge first moved aside to a name
  no Supervisor carries. An uninstall that keeps the Supervisor moves its program, its kept
  previous version and its kind's `data` root into such a tombstone too, filled under a name of its
  own and renamed last, in `supervisor::uninstall`; a start reaps what an uninstall left. What
  the Client changes where the process account writes, it reaches through
  `platform::storage::handle`, on top of `hivevm_nofollow::at`, one directory handle at a time
  from a root of its own — the state directory, the Supervisors' root, a Supervisor's directory —
  beneath which no link is followed. On Windows that is `platform::win32::files`, which
  sets a DACL on one handle at a time and walks a tree itself, never into a link, with the ACE
  inheritance rules in `platform::win32::acl`; the install's hand-over and its take-over of the data
  root walk the same way. `supervisor::agent`, an Agent's decisions, names five more ports there:
  `AgentStorage`, which `platform::storage::Storage` implements on the state directory,
  `HighWaterMarks`, which `platform::storage::HighWaterFile` implements on `state_dir` and every
  Supervisor of the Client shares
  ([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)),
  `PackageFloors`, which `packages::floors::FloorFile` implements on
  `<state_dir>/package-floors.json` and fetches from the endpoint, every Agent of the Client
  holding to it, the self-update included
  ([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)), `AuditRecord`,
  which `observability::audit::AuditFile` implements on `<state_dir>/audit/` and the Engine hands
  every Agent, for the refusals the Agent decides
  ([SEC-audit-records-chained](adr/SEC-audit-records-chained.md)), and `HostFacts`,
  which `platform::host::SystemHost` implements from the platform. It answers each Server message in
  `handle` and leaves three channels and its description each to a submodule: `packages`,
  `remote_config`, `connection_settings`, and `description`, what the Agent reports about itself.
  `platform::storage`, `connection::csr`, `connection::settings`, `connection::tls`,
  `config::init`'s writers of `supervisor.toml` and its CA copy, the staging, the state directory's
  creation and the `current` switch in `service::layout`, and the re-owning in `service::run_as`
  reach the data root, the state directory and the layout root through `hivevm-nofollow`: a
  directory held open without following a link at its name, read from and written to by name, each
  file written whole and renamed into place, because a privileged install works in directories the
  service's account owns
  ([CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md)). It reads
  every file one way: a regular file within a bound the caller names, into a buffer sized before it
  reads and wiped when dropped
  ([SEC-client-secrets-kept-close](adr/SEC-client-secrets-kept-close.md)). A path
  a privileged step did not choose itself is resolved by `hivevm_nofollow::read_privileged`,
  described below. The test `privileged_steps_follow_no_link` holds `main.rs`, `config::init`,
  `config::file`, `service/`, `connection::csr`, `connection::settings` and `connection::tls` to
  that, with the path-based calls that change or read a file left to them listed and justified, and
  each call of such a function listed by where it is made and why; a by-path `metadata` or `exists`
  check is not among them. `supervisor.toml` is read by a privileged step through
  `ClientConfig::load_held` and rewritten, by an install and by a Server-driven apply alike, through
  `config::file::replace`, in the held directory, which on Windows refuses a configuration directory
  that is a reparse point for the apply too; the run-time Client reads it by path with `load`. The
  privileged enrolment (`service::enrol`) reads the CA file and the bootstrap pair once, before it
  connects, into `ClientConfig::ca_pem` and `bootstrap_identity`: a regular file of at most 1 MiB,
  opened by its name in a held directory. `hivevm_nofollow::read_privileged` resolves the path one
  component at a time, and a root or the state directory it passes must hold the file directly;
  elsewhere a link on the administrator's path is followed. The questionnaire's bootstrap PKCS#12
  file and `--bootstrap-password-file` are read the same way. A path the questionnaire offers from
  `supervisor.toml` (`[tls] ca_file`, `cert_file`, `key_file`, which the service's account may
  write) and the answer keeps is refused where a link stands at its name, wherever it lies
  (`config::init::Offered`); so is every such path of a file a run that answered nothing kept
  (`service::enrol::prepare`). A run that answered the questionnaire or `--endpoint` hands the
  enrolment the endpoint and the CA certificates it copied (`config::init::Answered`), which stand
  in for what the file says by then; the answered CA file itself is read as the enrolment reads one,
  and only its certificates are kept. With `--proxy` and Basic, the install copies
  `--proxy-password-file` owner-only into the data root as `proxy-password`, the new file's
  `[proxy] password_file` names the copy, and the enrolment the run answered goes through the
  answered proxy; a kept file takes none of the proxy options
  ([CLT-proxy-tunnel-in-fleet-transport](adr/CLT-proxy-tunnel-in-fleet-transport.md)). `--endpoint`
  over a kept file refuses the enrolment where the file names another endpoint. With `--no-wait` the
  install connects to nothing: `service::enrol::leave` writes the identity it read into the state
  directory, owner-only, and starts the service. The service's start reads it back once, at most
  64 KiB (`take_left`), enrols with it through the install's loop before any Supervisor
  (`with_left`), and deletes it once the certificate is stored
  ([CLT-install-uninstall-scripts](adr/CLT-install-uninstall-scripts.md)). What else runs under the
  Client's or the process account — the self-update's and a Supervisor's program staging through
  `packages::install`, the Gateway's package cache, and the second service's purge on Windows, which
  goes by path — works by path in directories that account owns and no other account may write.
- **Client configuration** — `config` is what `supervisor.toml` may say and the rules it must meet
  ([DEV-programs-run-on-tokio-axum](adr/DEV-programs-run-on-tokio-axum.md));
  `config::file` reads it from disk, makes
  its
  directories absolute, finds the identity the state directory holds, reads the password file
  `[proxy] password_file` names, reads and deletes the enrolment token file `[enrolment]
  token_file` names, and redacts the text the Client reports as its effective configuration.
- **Client connection** — `connection::tls` decides which CA and which identity are in force, and
  `connection::transport` describes the upstream `Connection` from `supervisor.toml` and runs the
  Engine over it. The settings verification in `connection::settings`, the Gateway's upstream pool
  (`gateway::pool`) and its downstream listener, and the Supervisor Endpoint
  (`supervisor::endpoint`) use the same `hivevm-opamp`, `hivevm-opamp-connect`, `hivevm-transport`
  and `hivevm-tls` building blocks
  ([DEV-communication-libraries-count-senders](adr/DEV-communication-libraries-count-senders.md)).
  The
  Gateway's `revocations` keeps the list it fetches from its Server and refuses what that list names
  ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)), and its `floors` fetches
  both floors routes and hands the hosts behind it, on each, what it last fetched from that route,
  behind the same verdict
  ([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)). The Gateway's
  `cache` sees every offer `registry` hands down, fetches each artifact offered on the Server's
  route once into the state directory, and serves it on the downstream download route to the hosts
  it was offered to ([PKG-signed-packages-and-delivery](adr/PKG-signed-packages-and-delivery.md)).
  The route reads the held file one chunk at a time, as the response asks for it, and holds no
  thread while its peer waits. Which host the Gateway takes to speak for an `instance_uid` is
  decided in the core module `gateway::policy`; the cache holds the bindings and keeps them across
  restarts in the journal `gateway::store` reads and writes beside the artifacts; while that journal
  cannot be read the Gateway carries no downstream Agent
  ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)). With a bootstrap CA the
  Gateway tells an enrolling peer from a member and relays its one plain-HTTP enrolment request
  without a binding ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)).
  `gateway::rate` holds a token bucket per downstream host, or per enrolling peer's address, in a
  table of `hivevm_transport::rate`; the downstream endpoint and the download route take a token
  before
  they do anything else ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)). The
  downstream listener holds at most `[gateway] max_connections`. Past the cap it answers through
  `hivevm_transport::server::listen` and counts the refusal. `registry` hands a Server message to a
  downstream peer without waiting, and cuts a peer whose queue is full
  ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)).
- **Client engine** — `engine` routes the Server's replies to the Agents over one connection
  ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md)). The transports, the
  Gateway, telemetry (`observability::telemetry`) and the service runtime are adapters around it.
  `telemetry` exports the Client's own measures, among them the time left on each certificate and a
  Gateway's cache size and limit ([CLT-client-measures](adr/CLT-client-measures.md)). It counts
  a Gateway's open connections, its refusals by reason and each answer of its download route by
  its result
  ([CLT-client-measures](adr/CLT-client-measures.md)).
  `observability::span` records an operation's
  outcome on the span that measures it, which `telemetry` turns into the span status. `product`
  holds the product's name and title, fixed at build time
  ([CLT-installed-service-and-layout](adr/CLT-installed-service-and-layout.md)).
- **Client service** — `service` is what makes the Client an OS service, but for its log on disk,
  which `observability::logging` writes while it runs as a service. `logging` writes `logs/` through
  `CappedFile`, which keeps the parts within days, a size per part and a total size
  ([CLT-installed-service-and-layout](adr/CLT-installed-service-and-layout.md)). Its panic hook,
  installed first in `main`, logs a panic, records it in `last-panic.json` and ends the process.
  The next run reports and counts it
  ([CLT-panic-logged-ended-reported](adr/CLT-panic-logged-ended-reported.md)). `RemoteLevel`
  holds a log level an offer raised until its time runs out
  ([CLT-supervisor-set-and-log-level](adr/CLT-supervisor-set-and-log-level.md)).
  On Windows `service::windows` is the SCM
  runtime shim: it reports the service running and runs the same daemon body as the foreground.
  `service::manager` registers, starts, stops and deregisters the Client's
  service and, where a process account is named, the second service `<PRODUCT_NAME>-agents` beside
  it, and writes both systemd units, or both launchd plists, itself
  ([CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md)). What it
  asks
  of each manager stands in a module of that manager: `service::manager::systemd`,
  `service::manager::launchd` and `service::manager::scm`.
  `service uninstall --purge` then stops both services, deregisters them and removes the layout
  and data roots. A guard refuses roots that do not look like the registered install
  ([CLT-install-uninstall-scripts](adr/CLT-install-uninstall-scripts.md)).
  `service::layout` holds the layout root on Windows from the first write to the last
  ([CLT-installed-service-and-layout](adr/CLT-installed-service-and-layout.md)). `service::run_as`
  decides and checks the Client's account and the process account, and hands the roots over,
  leaving what the process account owns. On Windows `service::windows_config` sets the SCM's
  accounts, recovery actions and required privileges, and puts `<root>\current` on the machine
  `Path` ([CLT-install-uninstall-scripts](adr/CLT-install-uninstall-scripts.md)),
  `service::windows_rights` restricts the data
  root, `service::run_as` also grants the process account its share of the layout and withdraws a
  former account's grants, and `service::withdrawal` keeps the record
  of what an install left to finish — the former accounts to withdraw and the services to start
  again — under `HKLM\SOFTWARE\<PRODUCT_NAME>\WithdrawalPending`; the install lock that serialises
  `service install`, `uninstall`, `start` and `stop` is in `platform::win32`.
  `platform::process_marks` keeps every process of the program out of core dumps from its first
  line, and gives a Managed Process back the soft core limit it found
  ([SEC-client-secrets-kept-close](adr/SEC-client-secrets-kept-close.md)). `platform::locked` keeps
  the Client's long-lived secrets in buffers locked against swap
  ([SEC-client-secrets-kept-close](adr/SEC-client-secrets-kept-close.md)). It
  counts the locked buffers on each page and unlocks a page with its last one. The core names it as
  it names `zeroize`. `observability::audit` keeps the Client's hash-chained record of its own
  security decisions under `<state dir>/audit/`, linked by `observability::audit_chain`, the
  Client's own link of the chain, and `supervisor audit verify` walks it. It takes
  no lock, so a walk that breaks or misses a listed file reads the record once more, as
  `server audit-verify` does
  ([SEC-audit-records-chained](adr/SEC-audit-records-chained.md)). The adapters that
  take a decision write its entry; a core module hands its decision to the adapter that calls it.
- **Client self-update** — `packages::update` is the Client updating itself
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)).
  It owns the port
  `SelfUpdater` and
  `SelfUpdate`, the state the Engine keeps about it: armed or not, probation committed, restart
  due. `packages::update::installer` implements the port on the version directories and holds the
  start-up check of the process that follows an install. The run watches the probation deadline
  beside the transport. A deadline that passes before the commit rolls the version back
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)). The
  commit needs the Server's reply and the Supervisors the marker names healthy again; the Engine
  tells `SelfUpdate` when they are. Until then the marker records the reply and the Supervisors
  still down, and a deadline rollback names that cause.
  The Engine holds a verified self-update while a Supervisor installs, and the transport
  installs it after the reply that follows the last outcome
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)). A
  Supervisor whose remote configuration is `APPLYING` holds it the same way
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)). So does a
  version on probation until it commits; `SelfUpdate` tells the Engine whether it is
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)).
  `SelfUpdate` also holds the one retry of a rolled-back offer
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)), and the
  echo of a failed one
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)).
  `packages::update::installer` keeps the probation, the owed outcome, the retry and the echo in one
  record, `self-update.json` in the state directory. Each step replaces it whole by one atomic
  write, and a start reads it once
  ([CLT-self-update-one-lifecycle](adr/CLT-self-update-one-lifecycle.md)).

## How it runs

The few paths worth following end to end, such as a request, a job, or a build, and where state
lives between them. Only what a newcomer would otherwise reconstruct from code.

**A Configuration reaches an Agent.** An operator saves a Configuration through `api`, puts it
into a Deployment in `deployments`, and rolls the Deployment out; `fleet` replaces the assignment of
every Agent the Deployment's Selector claims with one release — the Package for its type and every
Configuration that fits its type, pinned by revision hash in `configs` — composes each Agent's
configuration and pushes the offer over the Agent's WebSocket, or answers the next poll with it.
On the Client, `engine` routes the offer to the Agent's Supervisor, which writes the entries into
the Supervisor's `config/` directory and hands its Plugin each entry's name, role and digest; the
Plugin answers with how its program runs on them, and `supervisor::host` restarts the process on
that, or signals it where the kind's manifest names a reload signal; the Agent reports `APPLIED` or
`FAILED` with the reason, and the Server stops offering once the reported hash matches
([SRV-configurations-compose-one-map](adr/SRV-configurations-compose-one-map.md),
[SRV-deployments-and-pinned-rollouts](adr/SRV-deployments-and-pinned-rollouts.md)). A
Configuration typed for the Client
itself carries `[[supervisor]]` blocks, which `reconfigure` checks and writes into
`supervisor.toml` before it starts or stops anything. Of the rest it reads only `[logging] level`,
and never writes it
([CLT-supervisor-set-and-log-level](adr/CLT-supervisor-set-and-log-level.md)). At start the
Client compares the blocks with the stored offer, and reports no applied set where they differ
([CLT-supervisor-set-and-log-level](adr/CLT-supervisor-set-and-log-level.md)).

**An Agent is placed under its Host.** Each Agent record names the Host it last arrived over — its
own, or the Gateway's behind one. `fleet` derives from it, per Agent, what its effective description
adds to its report: the `fleet.host.*` values of the Host it arrived over directly, and the labels
of its Client Agent — the Agent reporting `supervisor.kind.*` in the same group, which is the Host,
or behind a Gateway the machine the Agents report. It keeps that placement per group and places a
group again when a report, a label, a forget or a Gateway mark changes it, and on PostgreSQL when
another instance announces a binding of its Host, a Client Agent arriving behind its Gateway, or
the labels or the forgetting of a Client Agent that instance carries, and every group after a
missed notification, so every Selector match
reads the same description without a fleet-wide pass
([SRV-fleet-record-agents-hosts](adr/SRV-fleet-record-agents-hosts.md)).

**A package reaches an Agent.** An operator uploads an artifact into `packages` and signs its
entry there — `packages` checks the signature against `[packages] verification_key`, and an
ML-DSA-65 one against `verification_key_ml_dsa`, when the Server holds them, and only reports —
then puts the Package into a Deployment with a Selector and releases it, together with the
Configurations the Deployment holds. The Agent is offered the package
with its entry's Ed25519 signature, or, when it reports `opamp_fleet.package.signature =
ed25519+ml-dsa-65`, with both signatures, an entry without the ML-DSA-65 one being no candidate
for it ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)); the Client
downloads it from its own Server's origin and nowhere else, and `transport` serves it only when
`fleet` finds it
offered to an Agent the certificate's host speaks for, by the test `packages` shares with the
offer
([PKG-signed-packages-and-delivery](adr/PKG-signed-packages-and-delivery.md)). It reads the
artifact from the store one chunk at a time, as the response asks for it
([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md));
behind a Gateway the
Client downloads it from the Gateway's cache, which `gateway` fetched once from the Server. The
Client checks hash and signature in `packages`, and the
Supervisor swaps the program, keeps the previous one for its grace period and rolls back if the
new one does not stay up. A failed or refused offer is echoed from the Agent's
`package-echo.json` after a restart too
([CLT-supervisor-set-and-log-level](adr/CLT-supervisor-set-and-log-level.md)). A broken
download resumes within its attempt by `Range`, from the Server or a Gateway. The routes serve the
range by the rule in `fleet_protocol::download`. The Client's download and the Gateway's fetch ask
for it through one loop in `packages`
([PKG-resume-bound-counts-waits](adr/PKG-resume-bound-counts-waits.md)). The
loop counts the waits and the requests against the bound, and holds each body to one pace floor.
Before anything is downloaded, an offer below the floor the operator
signed for its Agent type is refused: the Client fetches the floors from its endpoint as they fall
due and keeps the highest that verifies
([PKG-versions-high-water-mark-floor](adr/PKG-versions-high-water-mark-floor.md)); a Client
holding both package keys fetches `/v1/package-floors/ml-dsa-65` instead and keeps a floor only
when both signatures verify. The Client's own
package goes through `packages::update` instead: a version
directory beside the running one, a self-check, the `current` pointer moved, and a restart on
probation that commits or rolls back.

**A Package leaves the hosts.** Taking a Package out of a Deployment never uninstalls it. An
operator uninstalls it by its own act, `PUT /api/v1/deployments/{name}/removals/{agent_type}`,
which `fleet::delivery` turns into a removal mark on the Deployment; the next press pins the
removal into the assignment of each Agent it moves, and `packages` offers such an Agent a package
set without the package, under a hash of its own. On the Client, the Agent's decisions in
`supervisor::agent` report `Uninstalling`, and the Engine hands the Supervisor's runner a
`RemovePackage`; the runner stops the Managed Process and moves what the package left into a
tombstone, which the second service and the Client delete. The Agent then omits the package, or
reports `UninstallFailed` with the reason, recorded in `package-echo.json` across a restart. The
Plugin is not told and keeps running; the Client's own Agent only echoes the offer. The Server
audits each outcome, and putting a Package of that type into the Deployment again ends the mark and
the removals it pinned
([PKG-uninstall-explicit-until-put-back](adr/PKG-uninstall-explicit-until-put-back.md)).

**A restart reports how it went.** `POST /api/v1/agents/{instance_uid}/restart` queues a restart
command with a fresh identifier, the Agent's last command in the core module `commands`, and
answers `202` with it. The command is marked sent when a connection takes it, and the status the
Agent reports under that identifier replaces it; a terminal one writes one audit entry,
`command.outcome`. Nothing whose status did not arrive is sent again. On the Client, a
Supervisor-backed Agent reports executing when it hands the restart to its runner, and completed or
failed by the runner's answer; a repeat of the identifier it handled last reports that status again
without a second restart.

**A host joins and stays.** The Server issues bootstrap certificates on an operator's request:
`bootstrap` checks the subject and the life, records what was issued, and asks its
`BootstrapSigner` port — the bootstrap CA with its key in `ca` — to make the key, sign, and
seal both into the PKCS#12 file it keeps, the key's only way out
([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)).
A fresh host presents a bootstrap certificate while an operator has
the enrolment window open — to the Server, or to a Gateway that relays its request — and proves it
in its CSR ([CLT-modes-and-gateway-bounds](adr/CLT-modes-and-gateway-bounds.md));
the request is filed under the fingerprint of the key it asks a certificate for and waits until
an operator approves or rejects it — a rejected key stays refused beyond the window, and may be
rejected before its request arrives — and the certificate it
gets names a new host and carries the subject values `tls` read from the bootstrap certificate
and `ca` checked again, never the CSR's; every renewal carries the predecessor's
([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)).
A host may instead ask with an enrolment token, which the Server shows once at its issue and
keeps only as a hash: the token goes to the enrolment listener, never through a Gateway; its
request waits in the same queue, and its certificate carries the token's subject values. A fleet
whose hosts all enrol by token sets no bootstrap CA at all
([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md),
[SEC-admission-bootstrap-ca-optional](adr/SEC-admission-bootstrap-ca-optional.md)).
A renewal of a certificate the register holds takes its Host and subject values from the register,
and is refused when the certificate carries another key than the register's entry. A certificate
outside the register renews under the Host derived from its issuer and serial, never its SAN's
([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)).
`service install` — asked through its questionnaire, or unasked with the bootstrap identity found
beside the program or in `--fleet-files` — and `service config` do this before the service is
registered: `service::enrol` runs the Client's own Agent over the ordinary `connection::transport`
with the bootstrap pair, or the identity a `bootstrap.p12` opened to, until the issued certificate
is in the state directory
([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)).
With `--enrolment-token-file`, the install copies the token into the state directory and starts
the service, and the service's start enrols with it (`service::enrol::with_token`) against
`[enrolment] endpoint`, then deletes the token file once its issued certificate has connected
([SEC-enrolment-bootstrap-or-token](adr/SEC-enrolment-bootstrap-or-token.md)).
From then on the Client renews at two thirds of the certificate's life,
proving with the old key which certificate it renews. A revocation closes the sessions it
concerns at once, on every instance by its notification, and follows every renewal.

**An instance is lost.** Killed, its connections are cut; frozen, its Agents end their
WebSockets after one heartbeat interval of silence. Each Agent reconnects after a delay drawn over
`[0, 30 s)`, through the balancer, to an instance that opens the Agent plane and still holds its
lease, which reads the Agent's record at its first report and takes it as its holder. Once the lost
instance's lease has lapsed, the instance that removes it closes its audit chain. The others serve
from what the lost instance committed to the database, the Operator plane included, which
instances of its own may serve
([SRV-instances-share-one-database](adr/SRV-instances-share-one-database.md)).

**A Supervisor starts its program.** Without a process account the runner starts the Managed
Process, its version probe and a package's preflight as the Client, and `supervisor::host` every
program a Plugin runs once through the same `Spawner`. Where `service install
--process-account` registered one, the Client's command line carries `--agents-socket` and the
process account's uid (on Windows its SID), and `service::runtime` hands every Supervisor the
`Spawner::Channel` of `supervisor::process`, over the `Channel` of `supervisor::channel`, instead:
each start, signal, stop and purge is a request to the second service, `supervisor run --agents`,
the same program from the same `current` under the process account, which streams the program's
output and exit back. The second service admits one connection at a time, from the Client's account
alone by the peer's credentials or the pipe client's token, and stops every program it started — by
process group on Unix, by job object on Windows — when that connection closes. Before it writes
anything, the Client accepts the connection only from the process the service manager runs as the
second service, which `service::manager::agents_process` asks of systemd, launchd or the SCM
([CLT-service-accounts-sysusers-network §19](adr/CLT-service-accounts-sysusers-network.md)).
Both ends refuse a peer of another build, and the one that `current` no longer names exits so its
service manager starts it from the new version. While the second service is away, a delivered
package is staged and
waits, and the Supervisor retries with backoff
([CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md)).

**A release is built.** One run of `release.yml` builds the Linux archives against glibc 2.28,
the `.deb`, `.rpm` and `.msi` from `packaging/`, and an image of each
Server program, `server` and `server-ha`
([OPS-releases-glibc-floor-installers](adr/OPS-releases-glibc-floor-installers.md)). It renders
`install.sh`, `install.ps1` and the winget manifest with the release's checksums
([CLT-install-uninstall-scripts](adr/CLT-install-uninstall-scripts.md)). Both scripts fetch
the release through the proxy their `--proxy` or `-Proxy` names. `install.sh` passes the proxy
options on to `service install`; `install.ps1` passes them to the `.msi` as `PROXY`, `NOPROXY`,
`PROXYUSERNAME` and `PROXYPASSWORDFILE`, which the `.msi` hands to `service install`
([CLT-proxy-tunnel-in-fleet-transport](adr/CLT-proxy-tunnel-in-fleet-transport.md)). The Linux
packages
ship `sysusers.conf`, which declares the service's account to `systemd-sysusers`
([CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md)).

**Where state lives.** The Server keeps all of its state under one `data_dir`, one directory per
domain and owner-only: `configurations/`, `deployments/`, `packages/` (metadata) and `blobs/` (the
artifacts, named by SHA-256, unless a bucket keeps them), `agents/` (each Agent's record, its labels
inside), `hosts/`,
`certificates/` (the register), `revocations.json`, `bootstrap/`, `enrolment.json` (the window and
its queue), `enrolment-tokens.json` (the enrolment tokens, by the hashes of their secrets),
`package-floors.json` (the floor of each Agent type) and `audit/`
([SRV-state-stores-contract-pair](adr/SRV-state-stores-contract-pair.md)). Beside them stands
`server.lock`, no record: the running Server holds the lock on it, and a second Server on the same
`data_dir` fails its start
([SRV-one-server-per-data-dir](adr/SRV-one-server-per-data-dir.md)).
With `[database] store = "postgres"` the records are rows of one PostgreSQL database instead, and
`data_dir` keeps, with the filesystem blob store, `blobs/`, `server.lock` and an archived `audit/`;
with the blobs in S3 too there is no `data_dir`, and an instance keeps nothing on its disk
([SRV-state-stores-contract-pair](adr/SRV-state-stores-contract-pair.md)).
On files the Server loads every record at startup and answers from memory; on PostgreSQL an
instance holds only the Agents connected to it, each read at its first report, and the Operator
plane reads the fleet from the database.
A restart on files restores the fleet from them and shows each Agent disconnected until it
reports; an
installation an older Server wrote is moved there once by `server migrate`. The Client keeps its
state
under `state_dir`: the issued certificate and key, the connection settings the Server offered,
the floors and high-water marks, `audit/`, `logs/`, `last-panic.json`, `self-update.json`, the
record of a self-update, a Gateway's `gateway-packages/`, and per Supervisor a directory with
`config/` and `program/`, and, once its kind or its Plugin
first needs them, `data/`, which the Managed Process writes into, and `state/`, the Plugin's own
and the Client's alone
([CLT-plugins-act-through-the-core](adr/CLT-plugins-act-through-the-core.md)). An installed
Client runs from
`versions/<version>/` through the `current` pointer
([CLT-service-accounts-sysusers-network](adr/CLT-service-accounts-sysusers-network.md)).
