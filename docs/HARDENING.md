# Hardening the Client–Server Link

**This document is a backlog, not a decision.** Everything below is a *candidate* measure for
hardening the connection between the Client and the Server: written down so it can be picked up
deliberately later instead of being rediscovered, and ordered so the cheap wins are not buried under
the expensive ones. Nothing here is binding. Each measure states what it would cost and what still
has to be established, and the ones that constrain the architecture say so and name the ADR they
would have to supersede — by topic, since the number does not exist yet.

Every measure is stated here in full, so this document can be read on its own. None below is a
conformance question: the Baseline requires none of it.

## Scope

The link this document is about is **Client ↔ Server**. In this project's vocabulary a Supervisor
lives *inside* the Client
([`crates/fleet-agent/src/supervisor/`](../crates/fleet-agent/src/supervisor/)) and
does not speak to the Server itself — the Client carries every Supervisor's Agent over its one
connection (CLT-modes-and-gateway-bounds, CLT-plugins-act-through-the-core). Where other OpAMP
material says "Supervisor ↔ Server", this is the link it means.

One adjacent surface is in scope because it terminates on the same host and carries the same
protocol: the **Supervisor Endpoint**, the loopback WebSocket each Supervisor serves for a Managed
Process's `opampextension` ([`endpoint.rs`](../crates/fleet-agent/src/supervisor/endpoint.rs)),
which
admits only the process its Supervisor started (CLT-modes-and-gateway-bounds).

Out of scope, and deliberately so: **authorization and multi-tenancy**, which the specification
names as non-goals, with one bound on the Agent plane: a host receives from the Server only the
configurations and packages released to an Agent it speaks for
(PKG-signed-packages-and-delivery),
on the Server and from
a Gateway's package cache alike. The boundary is worth
stating precisely because the host binding (SEC-enrolment-bootstrap-or-token §17) runs close
to it — *which Agent is speaking*, and so *what its host may receive from the Server*, is
authentication and belongs here; *what that Agent is allowed to do* beyond that is authorization and
does not.

## What already holds

Stated first so the list below is not read as a list of absences. On this link the project already
has:

- TLS on both transports, on both ends, with a private CA supported on the Client
  (SEC-tls13-transports-bounded).
- **One proof on the Agent plane, required in the handshake** (SEC-admission-bootstrap-ca-optional,
  `agent_cases::Admission`): a client certificate the client CA issued, valid and not revoked. No
  configuration admits a peer without one. The plane has no credential: `server.toml` refuses an
  `[auth]` section and a credential key in `[connection_offer]` at startup, and `/v1/opamp` and the
  download route read no `Authorization` header. The Client sends none, and nothing in
  `supervisor.toml` admits a host; its only secret on the Agent plane is its private key.
- Basic authentication over the **whole** Operator plane, the UI included (`[rest.auth]`,
  SEC-admission-bootstrap-ca-optional), required beyond the loopback, on a listener that is loopback
  until an operator publishes it (SEC-tls13-transports-bounded). A verification that
  succeeded is remembered by the SHA-256 of the header and compared in constant time
  (`credentials.rs`).
- Client certificates the Server issues itself through the Baseline's CSR flow, with the Agent
  keeping its private key — and with the request's `basicConstraints`, `keyUsage`,
  `extendedKeyUsage`, and SANs **overwritten** rather than carried over, so a CSR cannot ask for the
  powers of a CA ([`ca.rs`](../crates/fleet-server/src/trust/ca.rs)). Through a Gateway a CSR is
  signed only with a renewal proof, so a member behind it cannot obtain a certificate for the
  Gateway's host and its powers; one with a bootstrap proof is an enrolment, which the Server checks
  and an operator approves for a host of its own (CLT-modes-and-gateway-bounds).
- Message size limits enforced in both directions on both transports, and at the Supervisor
  Endpoint.
- **TLS 1.3 alone, on every connection of both ends**
  (DEV-shared-communication-libraries,
  SEC-tls13-transports-bounded): the process-wide
  provider carries the three TLS 1.3 suites and no other, every configuration pins TLS 1.3, and a
  peer offering only TLS 1.2 fails the handshake. The suites with a 256-bit key come first,
  AES-256-GCM before ChaCha20-Poly1305, and every listener chooses by that order
  (SEC-tls13-transports-bounded). Plaintext is accepted on `127.0.0.1` and `::1`
  alone and refused at startup anywhere else.
- **A certificate in the handshake, and enrolment by approval**
  (SEC-admission-bootstrap-ca-optional, CLT-modes-and-gateway-bounds): every Agent presents a client
  certificate the Agent plane and every Gateway ask for in the TLS handshake. A fresh host enrols
  with a bootstrap certificate from a CA of its own, only inside an operator-opened window, and only
  once an operator approves its request, which proves the bootstrap certificate it rests on with a
  signature of its key (CLT-modes-and-gateway-bounds). Repeated admission failures from one address
  are answered `429` before admission checks anything else, on both planes. On the Agent plane the
  TLS handshake and its client-certificate verification come before that, and a failed handshake is
  not counted as an admission failure.
- **Nothing installed unsigned, and downloads only from the Client's own Server**
  (PKG-signed-packages-and-delivery):
  a
  Client without the verification key takes no package, the Server offers no entry
  that carries no signature, and every download hop is held to `https://` and the Client's own
  Server origin before a request is sent. Every artifact is uploaded: the Server sends no request
  for a package anywhere and holds no source credential.
- **A connection cap per plane and bounded HTTP/2** (SEC-tls13-transports-bounded):
  `max_connections` closes a connection past the cap on accept, before any handshake, while the held
  ones keep working; HTTP/2 allows 100 concurrent streams per connection and drops a peer that
  leaves a ping unanswered.
- **Connection setup bounded on both of the Server's planes**
  (SEC-tls13-transports-bounded): a peer has 30 seconds to send its request line and
  headers, and 10 seconds to complete the TLS handshake, before it is hung up on — enforced below
  every other limit in this list, because it applies before a request exists and therefore before
  Admission ever runs.
- Package content hashed and Ed25519-verified always, with no unsigned posture: without a
  verification key, or for an offer without a signature, nothing is downloaded. Archive members are
  validated before anything is written.
- **Revocation that ends sessions** (SEC-admission-bootstrap-ca-optional): the Server keeps a
  persisted list of revoked certificates, by issuing CA and serial — at most 20 octets, as RFC 5280
  allows, so the list stays within what a Gateway reads — and extended along every renewal it
  signed. Admission refuses them on both transports and on the
  download, a revocation closes exactly the WebSocket sessions it concerns with `1008`, every
  session ends when the certificate that admitted it expires, and a kept-alive connection is
  refused on both transports and on the download once its certificate has expired.
- **A Gateway refuses what the Server revoked** (CLT-modes-and-gateway-bounds,
  SEC-admission-bootstrap-ca-optional): a host marked as a Gateway fetches the revoked certificates
  of the client CA every 30 s and refuses them downstream, closing the sessions they hold with
  `1008`; while it holds no list younger than 300 s it admits nobody. It forwards no `Authorization`
  upstream, and every upstream connection carries its own certificate alone. A Gateway that trusts
  the bootstrap CA lets a peer of it relay one plain-HTTP enrolment request and nothing else — no
  WebSocket, no binding, no offer, no download — and the Server checks the request's proof against
  its own bootstrap CA and revocation list (CLT-modes-and-gateway-bounds).
- **A CSR's claim to an `instance_uid` is checked** (SEC-admission-bootstrap-ca-optional): a CSR
  naming any `instance_uid` but its sender's is answered `BadRequest` before it is signed or queued
  — the Baseline's conditional MUST.
- **A certificate names its host, and a host speaks only for its own Agents**
  (SEC-enrolment-bootstrap-or-token §17, SEC-admission-bootstrap-ca-optional §12, and
  CLT-modes-and-gateway-bounds §18): the Server puts a host of its own in every certificate it
  signs; an `instance_uid` first reported with one host's certificate is not spoken for by another's
  — such a reporter is re-keyed — and a host holds at most three valid certificates. A renewal
  proves the certificate it renews with that certificate's key, so it keeps its host and chain
  through a Gateway too. An operator marks a Gateway, whose certificate then speaks for any Agent.
- **Key material and configuration readable by their owner alone**
  (SEC-admission-bootstrap-ca-optional §7, CLT-installed-service-and-layout §25): on Unix the
  private key, the stored connection settings and `supervisor.toml` are written `0600` in `0700`
  directories, a state directory `0710` that the process account's group only passes through where
  one is registered (CLT-service-accounts-sysusers-network). On Windows a system-scope install gives
  the
  default data root under `%ProgramData%` to the Administrators, whoever created it, drops every
  right in it that the install does not grant, cuts it off from the read right every local user
  inherits there, and leaves it to LocalSystem, the Administrators and the service account. A data
  root named with `--root` or `--data-root`, a state directory outside the data root, and a
  Supervisors' root outside both that the install creates beneath the layout root, is only cut off
  from inherited rights and left to the same accounts; a Supervisors' root that already exists, or
  that lies outside the data root, the layout root and the state directory, is left as it is, with a
  warning, and protecting it is the operator's. A local user acting while the install runs is not
  covered.
- **On Windows the Client runs under its own virtual account unless an operator names
  `LocalSystem`** (CLT-service-accounts-sysusers-network): a first registration, the MSI's included,
  registers `NT SERVICE\<PRODUCT_NAME>`, to which the install grants its roots and no group or
  privilege. Without a process account that account is the bound of what a Server-delivered
  configuration reaches on the host. A re-registration keeps the account the SCM holds;
  `--run-as LocalSystem` names `LocalSystem`, and every install under it warns that each Managed
  Process the Client starts itself runs as `LocalSystem`. Residual: a host registered as
  `LocalSystem` stays so until an operator moves it, and macOS runs the Client as root unless
  `--run-as` names an account.
- **A Managed Process can be kept from the Client's key and program**
  (CLT-service-accounts-sysusers-network): where the operator registers a process account, every
  program
  a Supervisor starts — the Managed Process, its version probe, a package's preflight — runs under
  it, started by a second service over a Unix socket or named pipe that admits the Client's account
  alone. It reads its own `program/` and `config/` and writes its data directories, and nothing else
  of the Client's: not the private key, the certificates, `supervisor.toml`, the logs or the
  environment, and no program it runs. On Windows it holds `SeChangeNotifyPrivilege` alone, so no
  `SeImpersonatePrivilege`, and runs in a job that ends with the Client's connection. An install
  that drops or changes the account withdraws what the former one was granted. Residual: the
  separation is opt-in, and a host without a process account runs every Managed Process as the
  Client; all Managed Processes share the one account, so they read one another's `config/`.
- **A Managed Process cannot take the second service's place by its socket or pipe, nor, on
  Linux and Windows, reach into it once it has closed itself**
  (CLT-service-accounts-sysusers-network §19): before the Client writes anything
  on a new connection it reads the process at the other end — `SO_PEERPIDFD` on Linux,
  `LOCAL_PEERPID` on macOS, `GetNamedPipeServerProcessId` on Windows — and accepts it only where
  systemd, launchd or the SCM runs that process as the second service. A Managed Process that
  replaces the socket or creates an instance of the pipe hears nothing: the Client closes the
  connection, logs an error naming the socket or pipe and the process, and waits for the second
  service as for one that is away. On Linux the second service's program marks itself not
  dumpable before it parses its command line or sets up its log, so from then on no process of
  the process account without `CAP_SYS_PTRACE` attaches to it, reads or writes its memory or takes
  its descriptors, whatever `kernel.yama.ptrace_scope` says, and it does not listen while it is
  traced. On Windows the second service's program gives its process and every one of its threads a
  protected DACL before it parses its command line or sets up its log: the process account, and
  for the process the Client's account, may only ask about it and wait for it, its owner only read
  that DACL, and only `LocalSystem` and the Administrators hold more. So a Managed Process, which
  holds no `SeDebugPrivilege`, can neither read nor write its memory, start or steer a thread in
  it, duplicate its handles, suspend it nor end it, and the second service does not listen while
  its process or a thread reads back otherwise; a thread the system starts for it later is closed
  within a second. The Client holds the pipe server's process open from before it asks the SCM
  until it has decided, so a process that ended in between is refused. Residual: on Windows the
  second service's process is open from its creation until its program's first act, and a thread
  its runtime or the system starts from its creation until it is closed, the runtime's for an
  instant and the system's for up to a second; on Linux where Yama
  is absent or `ptrace_scope` is 0, a Managed Process can kill the second service and attach to
  the one its service manager starts again between its `execve` and the mark, and as its tracer
  make it read a `TracerPid` of 0; on Linux before 6.5 and on macOS a process that listened and
  ended can leave its id to the second service, and on Windows one that ended before the Client
  opens the process the pipe names, which the Client does not tell apart;
  a Managed Process can remove or replace the socket, and the Client then finds the second service
  away; where the service manager cannot be asked — no system bus, a `launchctl print` that fails —
  no Managed Process starts until it answers again.
- **An install acts only on directories an administrator named or its roots hold**
  (CLT-installed-service-and-layout, CLT-service-accounts-sysusers-network §1): `supervisor.toml`
  belongs to the service's account, and `service install` and `service config` run as root or an
  Administrator. The state directory comes from `--state-dir`, else from the registration an earlier
  install wrote, and only then from the file, and from that only beneath the data root or the layout
  root. Beneath a root it is reached with no `..` and through no link or junction; anything else is
  refused before anything is written. A Supervisors' root the file places outside them is never
  created, restricted or handed over. The hand-over and the cut act on a link or junction itself on
  every platform.
- **A delivered Supervisor block reaches no further than the package signature**
  (CLT-supervisor-set-and-log-level): no environment or arguments beyond what the running block
  has or the operator allowed, and no file outside its own `config/` directory. Under
  CLT-supervisor-set-and-log-level §5's rule — no variable that steers which code a program
  loads, no
  value pointing where the Server delivers unsigned files — the Client refuses the names and
  placeholders the clause lists, and further loader variables (`PATHEXT`, `COMSPEC`, `NODE_PATH`,
  `PYTHONHOME`, `PERLLIB`, `PERL5DB`, `RUBYLIB`) and new values that start with a path under the
  Supervisors' root.
- **A privileged install follows no link the service's account placed**
  (CLT-service-accounts-sysusers-network): `service install` and `service config` run as root or an
  Administrator and write into the state directory and the layout root, which belong to the account.
  Each file there is read without following a link and written whole to a new name, then renamed
  over its own, so a link at the name is replaced and never written through. A state directory,
  `versions/` or version directory that is a link or junction is refused, and on Windows so is a
  data or layout root that is a reparse point; the data root is held open from the install's first
  write to its last. What `service config` re-owns is re-owned as the entry itself, and a file with
  a second hard link is skipped with a warning. `supervisor.toml` and the CA copy beside it are
  written the same way through the held data root; the copy holds only the certificates of the file
  the answer names, so a link there hands the account no other file; a state directory the install
  creates beneath a root is created one held directory at a time; and the `current` pointer is
  switched in the held layout root on Windows, while on Unix it is switched by name in the layout
  root, whose own name lies in a directory only root writes, each step acting on the name and
  following no link. A privileged step reads `supervisor.toml` through the held data root too. The
  enrolment of `service install` and `service config` reads the CA file and the bootstrap pair once,
  before it connects, and holds them in memory: each only as a regular file of at most 1 MiB, so a
  device or a FIFO is refused unread, and each by its name in a held directory, refusing a link
  there. The path is resolved one component at a time, `..` and every link on it included: a root or
  the state directory it passes must hold the file directly, and a path that goes on beneath one is
  refused, except the state directory directly in a root, which is held by its name without
  following a link there. Elsewhere a link on the administrator's path is followed. The
  questionnaire reads an answered CA the same way, the copy an earlier answer left included.
  A test holds the modules these steps run in to no path-based read, write, removal, rename or mode
  change outside a justified list (`privileged_steps_follow_no_link.rs`).
- **A privileged enrolment connects where its own run answered**
  ([CLT-service-accounts-sysusers-network §28](adr/CLT-service-accounts-sysusers-network.md)):
  a run that answered the questionnaire or `--endpoint` enrols with the endpoint and the CA
  certificates it answered, held in memory, and does not read them back from `supervisor.toml`,
  which the service's account can rewrite meanwhile. An answer without a CA leaves the built-in
  roots. `--endpoint` over a file the install keeps answers nothing, and the install refuses to
  enrol where the kept file names another endpoint, naming both. Residual: a run that answered
  nothing, such as an upgrade over an existing file, takes the endpoint and the CA from the file,
  read once as above; under a matching `--endpoint`, the CA still comes from the file. A `[tls]`
  path such a file names is the file's word, not the administrator's: it is read through no link
  at its name, wherever it lies, as a default the questionnaire offers from the file is. A kept
  `ca_file` that is a link, such as an entry of `/etc/ssl/certs`, is refused there; the file
  names the path the link leads to instead.
- **No credential in `server.toml` authenticates on its own**
  (SEC-admission-bootstrap-ca-optional §21): an operator's Basic password is kept as an Argon2id
  hash of at least the OWASP minimum, and a value in clear is refused at startup without being
  echoed. The Server offers no credential (SEC-connection-settings-never-plaintext).
- **An audit record of every security decision** (SEC-audit-records-chained): admissions and
  refusals, enrolment, issuance, revocation, operator acts and package outcomes, one hash-chained
  line each; no admission without its record, refusals aggregated per peer before they are queued
  and kept to half the queue so they cannot crowd out any other record, and no `Authorization` value
  in any line, not even as a hash.
- **Certificates live 30 days by default** (SEC-admission-bootstrap-ca-optional §8) and are renewed
  at two thirds of that; a test with lives of seconds watches three generations each replace the one
  before it expires (`certificate_renewal_e2e.rs`). A soak on real hosts before a rollout is the
  operator's.
- **An offered move to another TLS endpoint needs the Client's own CA file**
  (SEC-connection-settings-never-plaintext §5), so a Server cannot move the fleet to a host only a
  public CA vouches for.
- **The Supervisor Endpoint admits only the process its Supervisor started**
  (CLT-modes-and-gateway-bounds): a token made at every start, handed to the process in its
  environment, asked of every connection.
- **A package signature covers the Agent type, the version and the hash**
  (PKG-signed-packages-and-delivery):
  a signed
  artifact installs as its own type's program at its own version and nowhere else. **A Package
  version is SemVer** (PKG-versions-high-water-mark-floor): the Server creates no other,
  `package sign` signs no other, and a Supervisor takes no other. A Supervisor refuses a package
  whose version SemVer orders below the one its installed-package record names, or below the
  **high-water mark** of its Agent type — the highest version this Client has installed for the
  type, kept in `<state_dir>/package-high-water.json`, which no purge of a Supervisor's directory
  reaches; a file that cannot be read refuses every Supervisor package. **The operator signs a floor
  per Agent type** (PKG-versions-high-water-mark-floor), `opamp-fleetctl package floor`, below which
  no package of the type is taken: an old build signed under a version above the current mark, such
  as a long-ago pre-release of a later version, is kept off the fleet by one floor above it. Every
  Client fetches the floors from its Server or Gateway, keeps the highest that verifies against
  `[packages] verification_key` in `<state_dir>/package-floors.json`, and refuses an offer below it,
  a Supervisor's before downloading and its own update before staging; a Server
  that cannot sign can neither forge nor lower one, and only the host lowers the file. The Client's
  own self-update refuses an offered version that is not SemVer, one SemVer orders below the
  running build, and one below the floor of its own Agent type. Residual: a Server or Gateway can
  withhold a floor, so it takes effect on a host only once one that serves it has been reached.
- `TLSConnectionSettings`, `ProxyConnectionSettings` and offered `headers` refused on merit, so a
  Server cannot command a Client to weaken its own verification or plant a header on every
  connection of the fleet (SEC-connection-settings-never-plaintext §8,
  [`CONFORMANCE.md`](CONFORMANCE.md#mutual-tls-and-the-two-fields-still-refused)).

### Where each bound applies today

The list above is per mechanism; this is the same state per **surface**, since a rule that holds on
one listener and not on its neighbour is the failure mode worth seeing at a glance. ✅ in force,
⚠️ partial, ❌ absent.

- **Every listener below that serves OpAMP or the REST API** (`hivevm_transport::server::listen`,
  SEC-tls13-transports-bounded §24): ✅ a body or WebSocket message that has begun delivers
  64 KiB in every 60 s or is cut off — `408`, or a `1008` close — while nothing has a deadline and
  an idle connection is left alone.
- **Agent plane** — `127.0.0.1:4320` until an operator publishes it
  (SEC-tls13-transports-bounded).
  - ✅ TLS handshake ≤ 10 s · ✅ headers ≤ 30 s (HTTP/1) · ✅ message size, in both directions ·
    ✅ gzip bounded *after* decompression · ✅ Admission by client certificate
  - ✅ connections capped (`max_connections`) · ✅ HTTP/2 streams and pings bounded
  - ✅ failed admissions throttled per address · ✅ admitted members rate-limited per host, and
    per Agent within a Gateway's aggregate (SEC-tls13-transports-bounded), an enrolment
    through a Gateway per bootstrap certificate (CLT-modes-and-gateway-bounds)
- **Operator plane** — `127.0.0.1:4321` until an operator publishes it
  (SEC-tls13-transports-bounded).
  - ✅ TLS handshake ≤ 10 s · ✅ headers ≤ 30 s · ✅ Basic over the whole plane, required beyond the
    loopback (SEC-admission-bootstrap-ca-optional) ·
    ✅ Fetch-Metadata CSRF guard on the body-less `POST` routes, by `Origin` where a browser sends
    no Fetch Metadata
  - ✅ a Content-Security-Policy that names the UI's inline scripts by hash and forbids framing ·
    ✅ `nosniff`, `no-referrer` and HSTS (`max-age=31536000`, no subdomains) on every response ·
    ✅ `/api/v1` answers never cached
  - ✅ the package upload has no deadline, but is held to the floor above, and its size to
    `max_package_size_bytes` and the whole store, uploads still arriving included, to
    `max_total_package_bytes` · ✅ capped, HTTP/2-bounded and throttled as above
- **Client → Server**, outbound (`hivevm_opamp_connect::client::connection`,
  DEV-shared-communication-libraries).
  - ✅ request timeout 30 s on the polling transport · ✅ redirects refused outright ·
    ✅ reconnect backoff · ✅ message size in both directions · ✅ a wait the Server or a Gateway
    names capped at 300 s (SEC-tls13-transports-bounded)
- **Gateway endpoint** — the Client serving OpAMP downstream (CLT-modes-and-gateway-bounds).
  - ✅ TLS handshake ≤ 10 s · ✅ headers ≤ 30 s (HTTP/1), from the listener every OpAMP endpoint
    is served on
    (DEV-shared-communication-libraries)
    · ✅ message size, gzip after decompression, per-hop exchange timeout,
    `max_carried_agents` · ✅ no downstream `Authorization` forwarded; every upstream connection
    carries the Gateway's own certificate alone (CLT-modes-and-gateway-bounds)
  - ✅ a downstream peer that never finishes its headers after the handshake is hung up on
    ([`gateway_tls.rs`](../crates/fleet-agent/tests/gateway_tls.rs))
  - ✅ downstream connections capped (`[gateway] max_connections`, 10 000); one past the cap is
    answered `503` with a `Retry-After` of 1 to 30 s over HTTP/1.1 alone, then closed, logged and
    counted; at most 64 are answered at once, and one past those is closed on accept, before its
    handshake (CLT-modes-and-gateway-bounds)
  - ✅ a Server message is handed to a downstream peer's queue without waiting; a peer whose queue
    is full is disconnected, logged and counted, and the upstream reader reads on
    (CLT-modes-and-gateway-bounds)
  - ✅ every downstream report, enrolment request and package download rate-limited per host
    before anything else is done with it, an enrolling peer per address and an IPv6 one per /64,
    `[gateway.rate_limit]`, in at most 1 000 000 buckets, so one host cannot drain the aggregate
    the Server gives the Gateway (CLT-modes-and-gateway-bounds)
  - ✅ an enrolling peer — a bootstrap certificate, with `bootstrap_ca_file` — is refused a
    WebSocket and anything but one enrolment request `403`, binds nothing, and its place upstream
    goes with its exchange (CLT-modes-and-gateway-bounds)
  - ✅ an Agent's place in the upstream pool is released when the socket that carried it goes ·
    ✅ a plain-HTTP Agent's place goes when its binding makes room for another, so a peer that
    polls under ever new `instance_uid`s holds no more places than its host's `max_carried_agents`
    bindings (CLT-modes-and-gateway-bounds)
  - ✅ an `instance_uid` stays bound to the host of its first report across the Gateway's
    restarts, in `<state_dir>/gateway-packages/bindings`, written and synced before a report that
    relies on it is forwarded · ✅ a binding gives way only to another of its own host's, at the
    host's `max_carried_agents` and at the Gateway's total alike · ✅ a host's bindings end when
    the latest certificate it reported under has expired or is revoked, and a report under an
    expired certificate binds nothing · ✅ while the store cannot be read — a link, not `0600` or
    not the Client's on Unix, past 512 MiB, an unknown version, a damaged line before the last —
    or cannot be rewritten at start, every downstream Agent is refused `503` and the Gateway's own
    Supervisors go on (CLT-modes-and-gateway-bounds)
- **Supervisor Endpoint** — loopback, one Managed Process (`supervisor/endpoint.rs`).
  - ✅ headers ≤ 30 s (HTTP/1), from the same listener · ✅ connections served concurrently ·
    ✅ message size in both directions
  - ✅ a half-finished upgrade is dropped while other connections are served, and the endpoint
    serves the next one afterwards
    ([`endpoint.rs`](../crates/fleet-agent/src/supervisor/endpoint.rs))

What follows is therefore not "make it secure" but three narrower things: **close the windows during
which a revoked certificate still works**, **shrink the surface that sits beside the protocol**, and
**keep the link's cryptography ahead of a quantum computer**.

**Status of each measure below:** 🔴 not taken · 🟡 partly in force · 🟢 in force. Nothing is 🟢 here by
construction: a measure that reaches it moves up into [What already holds](#what-already-holds), the
way the connection-setup bound did when SEC-tls13-transports-bounded took it. The ✅/⚠️/❌
marks in that section are the same three states seen per *surface* rather than per measure.

## Post-quantum cryptography

🟡 **H20 — Move the link's cryptography to post-quantum algorithms, in hybrid steps.**
The TLS key exchange (X25519, P-256, P-384) and the certificates and CSRs (ECDSA P-256 and P-384,
Ed25519, and RSA where an operator's CA or a Server certificate uses it) are classical, and so are
the package and floor signatures of a host that holds the Ed25519 key alone. A large quantum
computer breaks all of them. The key exchange matters first, because traffic recorded today can be
decrypted later; a signature can only be forged once such a computer exists. The symmetric suites
and hashes (AES-GCM, ChaCha20-Poly1305, SHA-256/384) are not broken by it; Grover's search halves
the strength of their keys at most. A 256-bit key keeps 128 bits of it, so every connection
offers AES-256-GCM first, then ChaCha20-Poly1305, then AES-128-GCM, in every build. This
project's listeners choose by that order, and take AES-128-GCM only from a peer that offers
nothing else. As a client, this project leaves the choice to the server: a third-party server
that applies its own order may still pick AES-128-GCM
([SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md)). CNSA 2.0 asks for
AES-256; NIST holds AES-128 safe for decades, so AES-128-GCM stays for the peer that needs it. OpAMP
prescribes no algorithm — the CSR and certificates are PEM, the content hash is opaque and the
signature is Agent specific — so no step breaks the specification; what limits each step is what
the peers support. It goes in three steps, each hybrid so a classical peer still connects:

1. the key exchange as X25519MLKEM768 with X25519 beside it — **taken**
   ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). A build with the `post-quantum`
   feature, every release artifact among them, offers the hybrid first on every connection built
   from `hivevm_tls::provider()`, and X25519, P-256 and P-384 beside it, a server without P-384; a
   classical peer that takes X25519 connects without a HelloRetryRequest. A server that takes only
   P-256 or P-384 costs this project's client one, as before; a client that offers only P-384 is
   refused. ML-KEM-768 is Cryspen's `libcrux-ml-kem`: its portable and AVX2 code is formally
   verified, its NEON code is not, so every aarch64 build takes the portable code by a setting in
   `.cargo/config.toml`; constant time is best-effort, and the crate is not independently audited.
   X25519 and everything else stay on ring. Nothing requires the hybrid;
2. the package and floor signatures as Ed25519 together with ML-DSA-65 — **taken**
   ([SEC-post-quantum-hybrid](adr/SEC-post-quantum-hybrid.md)). A host whose
   `supervisor.toml` names both keys, from its first install through the fleet's files or by an
   edit, requires both signatures on every package and floor, its own update included; a host with
   the Ed25519 key alone is served as before. ML-DSA is only in a build with the `post-quantum`
   feature, off by default and on in every release artifact;
3. the certificates as ML-DSA chains beside the classical ones, once peers verify them — **open**.

**Cost of the steps taken:** a ClientHello about 1.2 KB larger in a build with the feature until
rustls remembers the server's group, one ML-KEM-768 operation on each side of a hybrid handshake,
the portable speed of ML-KEM on aarch64, and a key exchange group this project holds itself until
rustls ships one without aws-lc-rs.
**Cost of the open step:** certificates and CSRs of several kilobytes, and an ML-DSA signature
verifier in the TLS stack, which ring does not have.
**To work out:** what has to be true before the certificates move — ML-DSA in TLS 1.3 as a
standard, issuance through rcgen, verification in the other OpAMP implementations, and a browser on
the Operator plane; and which crate verifies ML-DSA in the handshake, since rustls offers it only
with aws-lc-rs, which
[SEC-tls13-transports-bounded](adr/SEC-tls13-transports-bounded.md) rejects and
`deny.toml` bans.

## The channels that put code on the host

Remote configuration and package delivery are the paths by which the Server causes code to run on an
Agent's host. They deserve at least as much attention as the transport, and arguably more.

**What a remote configuration can and cannot cause on a host.** The Server reaches a Client host
through seven channels. It **can** write any files into a Supervisor's own `config/` directory and
restart its process, except for a Supervisor the host lists in `[supervisors]
remote_config_disabled`, whose Agent takes no remote configuration and whose delivered block must
repeat the one it runs (CLT-supervisor-set-and-log-level); add, change, purge and restart
Supervisors
of the compiled-in kinds, each running a program from its own `program/` directory, except on a host
that sets `[supervisors] server_manages_set = false`, whose own Agent takes no Supervisor set
(CLT-supervisor-set-and-log-level); install any package signed with the operator's key into a
Supervisor, and a newer signed Client build into the Client itself; move the
fleet to another TLS endpoint its trust accepts, install a certificate for
the key the Client generated, and set its telemetry destinations; restart a Managed Process; and
re-key an Agent's `instance_uid`. What an Agent's own configuration language allows — a command it
names, a receiver bound to any port — it allows as the process's account; that is the product.
The `glpi` kind holds the GLPI Agent's Deploy task off on its command line, which no Configuration
overrides; its Configuration still names the GLPI server that drives every other task, and its
`local` key writes the inventory into any directory the agent's account may write
([CLT-glpi-agent-kind](adr/CLT-glpi-agent-kind.md)).
The switch of CLT-supervisor-set-and-log-level binds a name: while the Server manages the set,
it can remove a listed Supervisor and deliver the same agent under a name that is not listed, whose
configuration is then the Server's again. A host that also sets `server_manages_set = false` closes
that: the Server can neither remove the listed Supervisor nor add another
(CLT-supervisor-set-and-log-level). Both keys hold against the Server only while every
Supervisor whose
configuration language can run commands as the Client's account — a command an agent's configuration
names, the configuration a `command` kind's program reads — is in `remote_config_disabled`;
otherwise the Server can configure such a Supervisor to rewrite `supervisor.toml`, and the keys
change at the next start. Where a process account
is registered (CLT-service-accounts-sysusers-network), such a command runs under it, and it cannot
write
`supervisor.toml`. A signed Client
build can still replace the program that reads them where `[packages] self_update` consents
(CLT-self-update-one-lifecycle).

It **cannot**: write outside a Supervisor's `config/` (entry names are sanitized), or store there an
entry Windows cannot hold or two entries in one file (such an offer is refused); name a program
outside a Supervisor's `program/`, by absolute, rooted or escaping path, or a wrapped kind's program
at all; start a kind that is not compiled in; change any key of `supervisor.toml` but the
`[[supervisor]]` array — not the endpoint, `state_dir`, `[tls]`, the verification key or
`self_update`; apply a set with one bad block; purge outside the Supervisors'
root; install anything unsigned, from another origin than its own Server, or with an archive member
that climbs
out; serve a host from its download route an artifact that is not offered to an Agent the host
speaks for, or serve a host behind a Gateway an artifact the Gateway did not relay to one of
that host's Agents, or forward a report for an `instance_uid` bound to another host behind a
Gateway, before or after the Gateway restarts — within the residuals that the Gateway binds an
`instance_uid` to the host of its first report there, and that a member reaching the Server
directly may report one first, which the Gateway does not see (CLT-modes-and-gateway-bounds);
downgrade the Client or install a program that is not the Client as the Client; install a
Supervisor package below the highest version this Client installed for its type, or under a version
that is not SemVer — not by purging the Supervisor and adding it back under any name
(PKG-versions-high-water-mark-floor); switch to
plaintext, on the loopback neither, or keep a persisted move to plaintext that `supervisor.toml`
does not name; weaken TLS verification, set a proxy or plant a header; hand the Client a private
key. Each of these is enforced in the code, and most by a test.

## Verifying a measure is in force

A hardening measure is the kind of change that looks done as soon as code exists, because the thing
it prevents was already not happening in any test. So each one below states the observable that
proves it — and the rule for all of them is the project's own
([`AGENTS.md` §5](../AGENTS.md#5-quality-bar--definition-of-done)): **the check
must fail before the change and pass after**. A test that passes today verifies nothing about a
measure that has not been taken.

Each open measure adds a row here — its number, and the observable that proves it — and leaves
with the measure when it moves up into [What already holds](#what-already-holds).

- **H20** — the certificates: a peer that verifies only classical chains still connects. The key
  exchange and the signatures, taken, are held by the tests SEC-post-quantum-hybrid names.
