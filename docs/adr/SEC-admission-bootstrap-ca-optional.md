# SEC-admission-bootstrap-ca-optional: Admission by a client certificate alone, a guarded Operator plane, and a revocation list that follows renewal, with the CA keys in a file or on a token, and a bootstrap CA only where hosts enrol by bootstrap certificate

- **Status:** 🟢 accepted
- **Date:** 2026-12-10
- **Deciders:** Markus Brigl
- **Applies to:** Admission on `/v1/opamp`, the package download route and `/v1/gateway/revocations` in `crates/fleet-server/src/agent_plane/transport.rs`, their guard and the list's composition in `crates/fleet-server/src/agent_plane/agent_cases.rs`, the list's path and body in `crates/fleet-core/src/revocation_list.rs`, `crates/fleet-server/src/listeners/tls.rs` and `crates/fleet-server/src/trust/ca.rs`, the Operator plane's credential and guard in `crates/fleet-server/src/operator_plane/credentials.rs`, `crates/fleet-server/src/operator_plane/api.rs` and `crates/fleet-server/src/operator_plane/operator_cases.rs`, admission throttling in `crates/fleet-server/src/trust/throttle.rs`, the WebSocket session loop and the close frame `crates/hivevm-opamp-connect/src/server.rs` sends, the serial numbers `crates/fleet-server/src/trust/ca.rs` assigns, the revocation list in `crates/fleet-server/src/trust/revocation.rs` and `crates/fleet-server/src/stores/fs/revocation.rs`, the `/api/v1/revocations` route, the reading of a CSR in `crates/fleet-server/src/trust/ca.rs` and its handling in `crates/fleet-server/src/fleet/approval.rs`, the Client's identity, CSR and renewal in `crates/fleet-agent/src/config/mod.rs`, `crates/fleet-agent/src/connection/tls.rs` and `crates/fleet-agent/src/connection/csr.rs`, the identity it presents on a download in `crates/fleet-agent/src/packages/mod.rs`, the `[tls]`, `[client_ca]`, `[enrolment]`, `[admission_throttle]` and `[rest.auth]` sections of `server.toml`, the `[tls]` section of `supervisor.toml`, an `[auth]` section in either file, the Server's `hash-credential` and `pki status` commands in `crates/fleet-server/src/main.rs`, the `CertificateSigner` port in `crates/fleet-server/src/trust/signing.rs` and every PKCS#11 adapter beside the local CA in `crates/fleet-server/src/trust/pkcs11.rs` and `crates/fleet-core/src/pkcs11.rs`, the signing of bootstrap certificates in `crates/fleet-server/src/trust/bootstrap.rs` and the reading of the bootstrap CA's key in `crates/fleet-server/src/main.rs`, the `[pkcs11]` section of `server.toml` and its parsing in `crates/fleet-server/src/trust/sections.rs`, `config/server.toml`, the `pki init`, `pki token-init` and `pki bootstrap-ca` commands in `crates/fleet-tools/src/pki.rs`, the `cryptoki` dependency of the Server and of `crates/fleet-tools` in `Cargo.toml` and `deny.toml`, SoftHSM2 with its `softhsm2.conf` and token directory in the Dev Container and on the CI runner, `docs/ARCHITECTURE.md`, and every document that tells an operator where the CA keys live, or which settings `[enrolment]` needs

## Context

**A fleet that enrols by token alone needs no bootstrap CA.**
[SEC-enrolment-by-token §1](SEC-enrolment-by-token.md) puts `token_listen` into the `[enrolment]`
section of `server.toml`. Were `bootstrap_ca_file` required there, an operator who enrols every
host by token would still have to make a bootstrap CA. The Agent plane would then trust that CA in
every handshake, though no host ever presents a certificate from it. A root that nobody needs is
still a root: whoever holds its key, or a certificate it issued, reaches the enrolment path of the
Agent plane. Q-1, *Secure by default*, asks for no more trust than a configuration uses.

**What the human decided on 2026-12-09.**

- `[enrolment]` needs `bootstrap_ca_file` or `token_listen`, or both. Without a bootstrap CA no
  bootstrap certificate passes the handshake, the Agent plane trusts the client CA alone, and a
  host enrols by token.
- Without a bootstrap CA, `POST /api/v1/bootstrap-certificates` answers `409`, naming
  `bootstrap_ca_file`, as it answers today for a missing key.
- A key setting of the bootstrap CA without `bootstrap_ca_file` fails startup, naming the setting.
- Without a bootstrap CA, a certificate that no CA of the client CA file issued directly fails
  admission, rather than becoming a member's (decided on 2026-12-10 with the acceptance).

G-17 asks that every connection a Client opens to the Server be TLS 1.3 with a client certificate
in its handshake. It asks that the Server admit an Agent only over an unrevoked certificate of the
fleet's client CA, and that a certificate speak only for the Agents of its own host. The
[specification](../SPECIFICATION.md)'s Strategy *Security before convenience* and Q-1 *Secure by
default* ask for a refusal that names the setting wherever a configuration would weaken this. TLS
([SEC-tls13-bounded-input-capped-waits](SEC-tls13-bounded-input-capped-waits.md)) protects the
channel and authenticates nobody.

Q-2 asks that every wait, connection count and queue a peer can grow is capped. Admission keeps
such state per peer: the throttle's tables of addresses, the remembered Basic verifications, the
password hashes under way, the enrolment queue, the certificate register and what a host speaks
for. Each has a bound.

The Baseline treats authentication as transport-level: methods MAY be used and `401` MUST be
returned on failure. Its CSR flow keeps the private key on the host: a regular TLS connection, a
keypair and CSR generated by the Agent, a certificate issued by the Server as a local CA or by a
CA it proxies to, and `BadRequest` when issuance fails. It answers the bootstrap chicken-and-egg
with a bootstrap certificate the Server already trusts, and leaves the distribution of that
certificate out of scope. The specification forbids the Server to hand a host the private key of
its client certificate: that key is made on the host. The bootstrap key is the one key the Server
makes, and it is good only to ask for enrolment
([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).

**The Agent plane.** The client certificate is issued per host, lives 30 days, is renewed
automatically and can be revoked one at a time. It proves both that a peer belongs to the fleet
and which host it is. A credential shared by the fleet beside it would prove less and cost more:
see *Alternatives considered*. Forces that shape admission:

- **Ecosystem practice is static headers, with client certificates optional.** `opamp-go` clients
  send static headers; the Collector's `opampextension` sets `headers` or delegates to
  `basicauthextension` or `bearertokenauthextension`. Every peer of the Agent plane presents a
  client certificate in the handshake, so admitting on it alone excludes no client.
- **Authorization and tenancy are non-goals** of the specification: *that* a peer belongs to the
  fleet is in scope, *which* Agent may do *what* is not (Non-Goal *Authorization and
  multi-tenancy*).
- **`instance_uid` is self-asserted.** An Agent chooses it, and the Server may re-key it at any
  time with `AgentIdentification`. A certificate whose validity depended on matching it would die
  on a re-key the Server itself initiated.
- **A Gateway terminates.** A Client in Gateway Mode reads OpAMP to fold many Agents onto few
  connections ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)), so the certificate the Server
  sees belongs to the Gateway. The Gateway's own handshake is what proves a downstream peer.
- **A Client updates itself.** A Client may start with a `supervisor.toml` written for an earlier
  version, by the self-update of
  [CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md), with nobody at the host.
- **The Agent plane serves the package download besides `/v1/opamp`**
  ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). A handshake that
  requires a certificate requires it there too, so the Client's downloader must present one — to
  the Server, never to a mirror.
- **An approval means something only when the enrolling peer can be told apart.** A bootstrap
  certificate that chains to the same CA as an issued one is indistinguishable from it. A CA of its
  own makes an enrolment connection recognisable from its handshake.
- **The Baseline asks a Server to throttle.** `ServerErrorResponse` `Unavailable` with
  `retry_info`, and a plain-HTTP `429` or `503` with `Retry-After`, are its forms; the Client
  honours both.

**The Operator plane.** The Server authenticates *that* a request on the Operator plane carries the
operator's credential beyond the loopback, and does not distinguish *which* operator may do *what*
(Non-Goal *Authorization and multi-tenancy*). The specification counts that credential among what
it protects, and trusts the operator once authenticated (*Threats & Forbidden Actions*). A browser
cannot present a client certificate an operator does not already manage, and `server.toml` must
hold no credential that authenticates on its own. A Basic password is chosen by a person and needs
a password hash: Argon2id, at least the parameters OWASP names as its minimum (`m=19456`, `t=2`,
`p=1`), compared in constant time. The Server bundles only a rudimentary UI, one embedded page with
no frontend toolchain (Non-Goal *Shipping a production UI*). Whatever guards the API must guard
that page without a login form, a session store or a cookie. Tools whose UI is an operational page
(Prometheus, Alertmanager, Traefik's dashboard) use HTTP Basic behind TLS; tools whose UI is the
product (Grafana, BindPlane) ship sessions.

**A CSR's claim to an `instance_uid`.** The Baseline, in *Using instance_uid in the CSR*: *"The
Server MUST verify that the instance_uid field in AgentToServer message matches the instance_uid in
the CSR fields"*, so an Agent cannot ask for a certificate in another Agent's name. It prescribes
no field: the `instance_uid` may sit in *"one of the CSR fields (or part of the field)"*. The
subject of an issued certificate is descriptive
([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)): the
Server does not require it to match `instance_uid` and drops requested SANs. That alone would
leave the conditional MUST unmet, since a CSR that *does* carry an `instance_uid` would be signed
whatever it carries.
[`CONFORMANCE.md`](../CONFORMANCE.md#mutual-tls-and-the-two-fields-still-refused)
records how it is met. This project's Client puts its `service.instance.name` in the common name
and no `instance_uid` anywhere, so it never triggers that check. A peer implementation may, and
interoperability with one is a stated target
([API-protocol-checked-by-two-oracles](API-protocol-checked-by-two-oracles.md)). The difficulty is
recognising a claim without reading an ordinary descriptive subject as one. The Baseline's
`instance_uid` is 16 bytes and SHOULD be a UUID v7. Its textual form is the canonical
8-4-4-4-12 hexadecimal form of RFC 9562, which a host name or a product name does not take by
accident.

**Revocation.** With an Agent admitted by a client certificate and by nothing else, a certificate is
the one proof to revoke. Without a revocation list, a stolen certificate would stay good until it
expires. The certificate is checked once per WebSocket, at the upgrade, so a session could also
outlive its proof. G-17 and Q-1 ask that an identity the operator no longer trusts is not admitted,
however recently it was. The Baseline names the answer itself: *"Since the Server knows what
access headers and a client certificate the Client uses, the Server can revoke access to
individual Agents by marking the corresponding connection settings as 'revoked' and disconnecting
the Client."* The Server is the only party on this link that verifies anything, so revocation can
be Server state; there is no third party a CRL or OCSP responder would serve. Three facts shape the
list:

- **`rcgen` derives a serial from the SHA-256 of the public key when none is set.** A re-sent CSR
  for the same key would get the same serial twice, and such a serial says nothing the key
  fingerprint does not.
- **Renewal changes the key.** A Client renews at two thirds of its certificate's life with a new
  key (clause 10). A host that renewed shortly before its old certificate was revoked would carry
  on with the new one.
- **A Gateway hides its downstream certificates.** The Server sees the Gateway's certificate on a
  pooled upstream connection ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)). The downstream
  certificate stays on the downstream hop, and nothing of the downstream Agent's proof reaches the
  Server.

**The CA keys.** The certificate is worth only what the key that signs it is worth. The Server
signs two kinds of certificate: as the local client CA it signs every host certificate (clause
8), and as the bootstrap CA it issues bootstrap certificates on request
([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).

- A key kept as a file is a PKCS#8 PEM file that `opamp-fleetctl pki init` writes into the
  Server's directory and the Server reads unattended, unencrypted
  ([OPS-operator-program-fleetctl §7](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §16](OPS-operator-program-fleetctl.md)). Whoever reads
  `client-ca-key.pem` once, from the host, from a backup or from a snapshot of its disk, can sign
  a member certificate for any host until the CA is replaced. Nothing in the fleet would tell that
  certificate from a real one.
- Several Server instances on one PostgreSQL database
  ([SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md)) each need the CA
  keys. Copying a key file to every instance multiplies the places it can be read from, so an
  instance whose CA key is a file runs alone
  ([SRV-peer-is-host-or-certificate §2](SRV-peer-is-host-or-certificate.md)).
- A key on a token is made there by `opamp-fleetctl pki token-init` on the Server host and never
  leaves it ([OPS-operator-program-fleetctl §8](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §12](OPS-operator-program-fleetctl.md)).

The `CertificateSigner` port in `crates/fleet-server/src/trust/signing.rs` separates the signing of
a host certificate from the code that decides to sign it, and
`crates/fleet-server/src/trust/bootstrap.rs` signs the bootstrap certificates. The CA keys are ECDSA
P-256, which every PKCS#11 token supports. `rcgen` 0.14 signs with any key that implements its
`SigningKey` trait, so the same code builds the certificate and only the signature comes from
elsewhere. A hardware or cloud HSM costs money and operation that a first step does not need.
SoftHSM2 speaks the same PKCS#11 interface, is free, and runs wherever the Server runs. The Server
is built and tested against it and moves to a hardware token by naming another module. Whether the
Server keeps its records in files or in PostgreSQL does not change what a token protects.

## Decision

We will admit a peer to the Agent plane on one proof, a client certificate required in the TLS
handshake and checked against a persisted revocation list that follows every renewal, guard the
Operator plane with Basic credentials required beyond the loopback and kept only as a hash, refuse
a CSR whose `instance_uid` claims are not all its sender's, end each WebSocket session once
the certificate that admitted it is revoked or expires, keep each CA key in a file or on a token
the Server reaches over PKCS#11, generated there and never leaving it, built and tested against
SoftHSM2, and trust a bootstrap CA only where the fleet enrols by bootstrap certificate.

LOOPBACK below means the IP literals `127.0.0.1` and `::1`. A host name is never loopback,
`localhost` included.

1. **The Agent plane has no credential of its own.** `server.toml` has no `[auth]` section. The
   Server refuses one that is present at startup, with a message naming `[auth]` and saying that
   the Agent plane admits by client certificate alone. `/v1/opamp` and the download route read no
   `Authorization` header. The Server ignores one that is sent and never refuses it, so a Client
   that still sends one is admitted on its certificate. The Agent plane sends no
   `WWW-Authenticate` challenge.
2. **The Operator plane's credential primitive.**
   - The Server verifies a presented Basic password against the named user's Argon2id hash.
   - An unknown user costs the same verification, against a hash made at startup. That hash has
     the highest cost any user's hash has, so the answer's timing does not tell which users exist.
   - A password hash runs on a blocking thread, at most four at once. Past that the Server answers
     a request `503` with `Retry-After: 1`.
   - Before a credential is checked, the attempt is counted against the throttle of clause 19.
     Failures and attempts under way together must not exceed `max_failures`. An IPv6 peer is
     counted by its /64
     ([`credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs)).
   - The Server remembers a verification that succeeded for ten minutes, by the SHA-256 of the
     whole header value. The table holds at most 1 024 entries. The Server compares that value in
     constant time with `constant_time_eq`.
   - The Server never remembers a failed verification, and it counts toward the throttle of
     clause 19.
3. **The Client sends no credential.** `supervisor.toml` has no `[auth]` section.
   - The Client ignores one that is present, with one notice at startup naming the section, and
     sends nothing from it. A Client updated by the Server must keep connecting.
   - The Client drops an `Authorization` header persisted with connection settings when it loads
     them ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
   - The Client logs a `401` as an admission failure and retries with the transport's backoff.
   - The communication layer refuses `ws://` and `http://` to a host that is not LOOPBACK
     ([DEV-ten-crates-drivers-apart §8](DEV-ten-crates-drivers-apart.md)).
4. **What the Server offers reaches only admitted members.** The Server sends a
   connection-settings offer, and a `[telemetry_offer]` carrying headers, only on a connection
   whose certificate the client CA issued. An enrolment connection
   ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md))
   receives no offer but the certificate it asked for.
5. **Client certificates on both transports, required in the TLS handshake.**
   - `[tls] client_ca_file` in `server.toml` is required. The Server refuses a configuration
     without it at startup, naming the key.
   - The Agent plane's listener verifies with `ClientAuth::Required` in `hivevm-transport`. Its
     roots are the client CA and, while `[enrolment]` names a `bootstrap_ca_file`, the bootstrap CA
     (clause 17).
   - The client CA file may hold a classical and an ML-DSA client CA
     ([SEC-agent-plane-ml-dsa-chains §6](SEC-agent-plane-ml-dsa-chains.md)).
   - A peer presenting no certificate, or one that chains to neither, fails the handshake and
     reaches no handler.
   - `PeerCertificate` carries the handshake's certificate into the request. `/v1/opamp` still
     answers `401` without one, a second line behind the handshake.
   - The Client presents its identity on `wss://` (its rustls `ClientConfig`) and on `https://` (a
     reqwest `Identity::from_pem`).
6. **The certificate is the whole of admission.** A connection is a member's when the client CA
   issued its certificate directly, and the certificate is valid and not revoked (clause 31). Any
   other certificate that passes the handshake makes an enrolment connection (clause 17). No
   configuration admits a peer without a certificate. Behind a Gateway, the Gateway's handshake
   proves the downstream peer (clause 11).
7. **A Client has two sources for its identity, and the issued one wins.**
   - An operator may provision one in the `[tls]` section of `supervisor.toml`: `cert_file` and
     `key_file`, both or neither, beside `ca_file`.
   - The Client stores a Server-issued pair in `state_dir` as `client-cert.pem` and
     `client-key.pem`.
   - The stored pair outranks the file, the same precedence persisted connection settings have.
     Deleting it reverts to what the operator wrote.
   - The Client writes the private key `0600` on Unix. On Windows it inherits the state
     directory's ACL ([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)).
8. **The Server signs CSRs as a local CA while `[client_ca]` is configured.**
   - `[client_ca]` names `cert_file`, `validity_days` and the CA's key.
   - `validity_days` defaults to 30. `0` is refused, and so is a value above 90
     ([SEC-client-certificate-life-bounded §1](SEC-client-certificate-life-bounded.md)).
   - A month bounds what a certificate stolen unnoticed is good for. Renewal starts at two thirds
     of the life (clause 10), so a host has the last ten days of a 30-day certificate to renew on
     its own.
   - The classical key is exactly one of `key_file`, a PKCS#8 PEM file, or `key_label`, the label
     of a private key object on the `[pkcs11]` token. Naming both or neither fails startup, naming
     the two keys.
   - `[client_ca]` may name an ML-DSA pair beside the classical key. The pair in its place waits
     for the deferred move of the fleet to ML-DSA
     ([SEC-agent-plane-ml-dsa-chains §6](SEC-agent-plane-ml-dsa-chains.md)).
   - The key is its own, never the listener's, because the CA key is the fleet's trust anchor.
   - The Server declares `AcceptsConnectionSettingsRequest` only while the section is present.
   - A Client that holds no Server-issued certificate, or holds one in its renewal window,
     generates a keypair and a PEM CSR locally. It sends the CSR as
     `ConnectionSettingsRequest.opamp.certificate_request`, and only once the Server has declared
     the capability (the pessimistic gate on sending in
     [SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)).
   - The Server signs a CSR at once on a connection whose certificate chains to the client CA. A
     CSR on an enrolment connection waits for an operator
     ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
   - A move to ML-DSA waits for an operator too, once the deferred move of the fleet is under way
     ([SEC-agent-plane-ml-dsa-chains §14](SEC-agent-plane-ml-dsa-chains.md)), in two cases:
     - its chain is not rooted in an approved enrolment;
     - it is not the Host's first move.
   - The Server refuses a renewal of either kind when the register holds the renewed certificate
     under another key. This holds in every build (the human, 2026-12-05).
   - The Server answers a CSR that does not parse, or that arrives while no `[client_ca]` is
     configured, with a `ServerErrorResponse` of type `BadRequest`.
   - The issued certificate travels back as an ordinary connection-settings offer with no private
     key in it.
9. **A bootstrap certificate carries a host to its first CSR, and an operator approves it.** The
   bootstrap CA issues it, never the client CA, and the Server tells it apart from an issued one by
   that issuer. The Server issues it
   ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)). Any
   number may be valid at once, one per customer, site or batch as the operator chooses, because
   none opens anything on its own. It needs an open enrolment window
   ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md)) and an operator's
   approval
   ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
   A short validity limits its reach. Handing it to a host is the operator's job.
10. **Renewal starts at two thirds of the validity, and the old certificate stays until the new
    one is proved.** The Client asks again once its certificate is two thirds through its life. It
    keeps presenting the old one until it has verified the candidate by connecting with it (the
    verification by connecting in
    [SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)). On
    failure the previous certificate stays in force, and the Client reports the offer `FAILED`.
11. **Mutual TLS is per hop, and a Gateway's handshake admits the peers behind it.** Between an
    Agent and the Server through a Gateway there are two mutual-TLS connections, each proving the
    peer at that hop.
    - The Gateway holds its own client identity for the upstream leg, obtained through the same
      CSR flow.
    - It admits a downstream peer by its handshake against the fleet's client CA and the Server's
      revocation list.
    - Where it holds the bootstrap CA's certificate, it admits a peer presenting a bootstrap
      certificate as an enrolling peer.
    - [CLT-modes-and-gateway](CLT-modes-and-gateway.md) decides this admission and the Gateway's
      downstream TLS keys.
    - The Server admits the Gateway. The Gateway's mark
      ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md))
      lets its certificate speak for the Agents it carries.
12. **Admission is a fleet-wide trust boundary, and within it the host is the only bound between
    Agents.** A report's `instance_uid` is self-asserted. An admitted peer may report under any
    `instance_uid` its host speaks for
    ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)),
    and through a Gateway under any at all. Per-Agent authorization is not added: binding a
    certificate to one `instance_uid` breaks Server-initiated re-keying, certificate renewal and
    Gateway Mode. Operators who need isolation between mutually distrusting Agents put them behind
    separate Servers or network segments. [`SECURITY.md`](../../SECURITY.md) and the Server's
    admission and identity module docs state this.
13. **The Operator plane is guarded as a whole by `[rest.auth]`, Basic only, required beyond the
    loopback.** This is the authentication of the operator's credential that the specification's
    Non-Goal *Authorization and multi-tenancy* and its *Threats & Forbidden Actions* name.
    - `[rest.auth] basic_users` is a map of `user = "$argon2id$…"` (clause 21). Several users allow
      rotation and the withdrawal of one operator's credential.
    - `basic_users_file` names a file holding that map instead
      ([SRV-configuration-toml-and-environment §5](SRV-configuration-toml-and-environment.md)).
    - A section with no user, or an entry with an empty name or password, fails at startup.
    - The Server refuses at startup a `[rest] listen` that is not LOOPBACK without `[rest.auth]`,
      with a message naming both keys.
    - While the section is present, every route on that listener answers `401` with
      `WWW-Authenticate: Basic realm="opamp"` without a matching credential. That covers
      `/api/v1/…`, `/api/v1/openapi.json`, `/api/v1/docs` and the UI at `/`. The browser prompts
      natively and re-sends the header, so the UI needs no login page, session or cookie.
    - On a LOOPBACK `listen` the section stays optional, and the plane's loopback default
      ([SEC-tls13-bounded-input-capped-waits §8](SEC-tls13-bounded-input-capped-waits.md)) is what
      protects it.
    - The section leaves the Agent plane, the package download included, untouched.
14. **A re-sent credential is not a cross-site licence.** The body-less `POST` acts on the Operator
    plane refuse a request whose `Sec-Fetch-Site` says it is cross-site (`403`). Every other
    mutating route is a JSON `PUT`/`DELETE`, which a browser sends only after a preflight. This
    Server answers that preflight for nobody.
15. **A cleartext operator password is refused, not warned about.** A `[rest] listen` that is not
    LOOPBACK must serve TLS. The Server refuses at startup a configuration that would serve that
    plane in plaintext, naming the setting. A TLS-terminating proxy in front reaches the plane on a
    LOOPBACK `listen`.
16. **The operators' credential is the only one, and it carries no roles.** It never reaches an
    Agent's host. Every authenticated operator can do everything the plane offers.
17. **Enrolment has a CA of its own, where hosts enrol by bootstrap certificate.**
    - `[enrolment]` in `server.toml` names `bootstrap_ca_file`, `token_listen`
      ([SEC-enrolment-by-token §1](SEC-enrolment-by-token.md)), or both. A section with neither
      fails startup, naming both keys.
    - `[enrolment] bootstrap_ca_file` names the CA that issues bootstrap certificates. Exactly one
      of `bootstrap_ca_key_file`, PKCS#8 PEM, or `bootstrap_ca_key_label`, a private key object on
      the `[pkcs11]` token, names its key.
    - The handshake accepts a certificate from the client CA or, while `bootstrap_ca_file` is set,
      from the bootstrap CA (clause 5).
    - A connection is a member's only when a CA in `client_ca_file` issued its certificate
      directly. While `bootstrap_ca_file` is set, any other is an enrolment connection, from the
      bootstrap CA or from an intermediate below either CA. So no chain lifts a bootstrap
      certificate into the fleet.
    - Without `bootstrap_ca_file`, a certificate that no CA in `client_ca_file` issued directly
      fails admission. A fleet whose members hold certificates below an intermediate lists that
      intermediate in `client_ca_file`.
    - The Server refuses to start on any of these:
      - a bootstrap CA that shares a certificate with `client_ca_file`;
      - a bootstrap CA key that is the client CA's key or does not match `bootstrap_ca_file`;
      - both or neither of the two key settings when the Server is to issue;
      - either key setting without `bootstrap_ca_file`, naming the key setting;
      - an `[enrolment]` with neither `bootstrap_ca_file` nor `token_listen`;
      - an `[enrolment]` without `[client_ca]`.
    - Without either key setting, enrolment works with bootstrap certificates made elsewhere. The
      Server then answers `POST /api/v1/bootstrap-certificates` with `409`, naming the missing key.
    - Without `bootstrap_ca_file`, the Agent plane trusts the client CA alone, as without
      `[enrolment]`, and no bootstrap certificate passes its handshake. A host enrols by token on
      the enrolment listener ([SEC-enrolment-by-token](SEC-enrolment-by-token.md)). The Server
      answers `POST /api/v1/bootstrap-certificates` with `409`, naming `bootstrap_ca_file`.
    - Without `[enrolment]` no bootstrap certificate passes the handshake, and a host gets its
      first certificate from an operator.
18. **The package download is reached with a client certificate.** Its route on the Agent plane
    sits behind the same handshake as `/v1/opamp`
    ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)). The route requires a
    certificate from the client CA, and answers a bootstrap certificate `401`. The Client presents
    its certificate only to the Server's own origin, the scheme, host and port of its OpAMP
    endpoint. It presents none to any other host, or on a redirect hop that leaves that origin
    ([PKG-signed-packages-and-delivery](PKG-signed-packages-and-delivery.md)).
19. **Repeated admission failures from one peer address are throttled.**
    - `[admission_throttle]` in `server.toml` sets `max_failures` (default 10), `window_secs`
      (default 60) and `backoff_secs` (default 300).
    - Every `401` on `/v1/opamp` and on the download route counts as a failure of the peer's IP
      address.
    - A peer address with `max_failures` failures within `window_secs` is in back-off for
      `backoff_secs`. Each plain-HTTP request is answered `429` with `Retry-After` set to the
      remaining seconds. Each WebSocket upgrade `GET` is refused the same way before the upgrade
      completes.
    - A success clears nothing, so failures only age out of the window. Behind a shared address a
      member's success would otherwise wipe a guesser's count.
    - The Operator plane counts its own `401`s the same way, in a table of its own.
    - Each table holds a bounded number of addresses. When it is full, the Server drops first the
      address heard from least recently that is not in back-off.
    - On the Agent plane a `401` follows a handshake that succeeded: a revoked certificate, or a
      bootstrap certificate on the download route. So the throttle does not stop guessing. It
      bounds what a refused host that keeps retrying costs in handshakes, revocation lookups and
      audit entries ([SEC-append-only-audit-record](SEC-append-only-audit-record.md)).
20. **Enrolment reaches the Server directly or through a Gateway, and the Server decides it.** A
    host enrols by connecting to the Server, or through a Gateway that holds the bootstrap CA's
    certificate. That Gateway admits it as an enrolling peer and relays its one CSR, which carries
    a bootstrap proof, and nothing else it sends
    ([CLT-modes-and-gateway §24](CLT-modes-and-gateway.md)). The Server decides a relayed
    enrolment as any other
    ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)). The
    Server signs as a renewal a CSR that a Gateway forwards from a peer that holds a client
    certificate. An operator may also provision a host with a client certificate.
21. **No credential in `server.toml` authenticates on its own.**
    - An entry of `[rest.auth] basic_users` is an Argon2id PHC string with at least `m=19456`,
      `t=2` and `p=1`, a 32-byte output and a 16-byte salt.
    - The Server refuses any other value at startup, with a message naming the section and the
      user. The message never echoes the value.
    - `server hash-credential --basic` reads the password from standard input, without echo on a
      terminal, and prints the line to paste.
    - The hashing adds the RustCrypto `argon2` crate and no system dependency.
22. **A claim is a canonical UUID in text.** A claim is thirty-two hexadecimal digits in groups of
    8, 4, 4, 4 and 12 joined by hyphens, in either case. It may stand alone or as part of a longer
    value, the Baseline's "part of the field". The Server reads the `urn:uuid:` prefix of RFC 9562
    the same way. A run of 32 hex digits without hyphens is not a claim: it is what a fingerprint
    or a hash looks like.
23. **Every value is searched.** The Server searches for claims in each attribute of the subject,
    read as text whichever string type encodes it. It searches each requested SAN of a type that
    carries text: DNS name, URI, e-mail address. The Server reads a SAN for this check only, and
    still drops it from the certificate
    ([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
24. **The sender is the message's `instance_uid`.** The Server compares each claim byte for byte
    with the `instance_uid` of the `AgentToServer` that carries the CSR. It takes that value as the
    message states it, before any re-key the same message causes. On an enrolment connection it is
    the same field.
25. **A mismatch is refused, a match or no claim is signed.**
    - The Server answers `BadRequest` to a CSR with one claim that differs from the sender's. The
      answer names the mismatch without echoing the CSR. Such a CSR never reaches the signer or the
      enrolment queue.
    - The Server signs a CSR whose claims all match as any other.
    - The Server signs a CSR with no claim as clause 8 and the renewal proof
      ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)) decide. This project's Client sends such
      a CSR.
26. **The Server gives every certificate it signs a random serial.** The serial is 16 bytes from the
    system's secure random source, with the top bit cleared so that the encoding stays positive.
    Two certificates from one key have two serials.
27. **A revoked certificate is named by its CA and serial.** `POST /api/v1/revocations` with
    `{"certificate": {"authority": "client" | "bootstrap", "serial": "<hex>"}}` revokes one, under
    every certificate of that CA file. The client CA covers certificates the Server signed and
    those an operator provisioned from it. The bootstrap CA lets an operator revoke a lost
    bootstrap certificate. The Server answers `400` to an authority it does not have, so a typo
    cannot pass for a revocation.
28. **A revocation follows renewal.** A certificate is revoked when it, or any predecessor in its
    chain in the certificate register
    ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)), is on the list. The
    Server refuses a connection that presents a revoked one before it reads its CSR. An open
    session re-checks its certificate before the Server signs a CSR it carries.
29. **There is no credential to revoke.** The Server answers `POST /api/v1/revocations` with
    `{"credential": …}` with `400`, naming the field and saying that the Agent plane admits by
    client certificate alone. The Server drops a credential entry on the persisted list when it
    loads the list. One log line names the number of entries dropped. The Server writes the list
    back without the entry, and starts either way.
30. **A revocation can be lifted.** `GET /api/v1/revocations` lists each entry with its id, kind,
    time, authority and serial. `DELETE /api/v1/revocations/{id}` removes one, and is answered
    `404` for an unknown id. Lifting one takes effect at the next connection; it reopens nothing.
31. **Admission checks the list after the handshake.** On `/v1/opamp` and on the download route,
    the Server answers a peer whose certificate is revoked `401` without a challenge. Every
    refusal behind the handshake is answered so. The failure counts toward its admission
    throttle. The answer does not say that the certificate was revoked.
32. **A revocation ends the sessions it concerns, and only those, on every instance.**
    - Each instance records, per WebSocket session, the issuer and serial of the certificate that
      admitted it.
    - On the filesystem store the one Server holds every session. A revocation reaches them in
      process as it is committed, through the revocation list's subscription.
    - On PostgreSQL a revocation committed on any instance reaches every instance by its
      notification ([SRV-peer-is-host-or-certificate §9](SRV-peer-is-host-or-certificate.md)).
      After a missed notification it arrives by the re-read of
      [SRV-peer-is-host-or-certificate §10](SRV-peer-is-host-or-certificate.md).
    - Either way the instance checks it against every open session there at once. A session checks
      itself once more as it starts, so a revocation landing during its admission is not missed.
    - The instance closes a session the revocation concerns with WebSocket close code `1008`
      (policy violation) and the reason `revoked`. It does not touch other sessions.
    - On plain HTTP the Server admits every request anew, against the list the instance holds, so
      it refuses the next poll.
33. **A session ends when its certificate expires.** The Server closes a WebSocket session with
    `1008` and the reason `certificate expired` at the `not_after` of the certificate that
    admitted it. A Client renews at two thirds of the life and reconnects to prove the new
    certificate, so a healthy fleet never meets this close. It ends what renewal did not replace.
34. **The list reaches the Gateways from a route of their own.**
    - `GET /v1/gateway/revocations` on the Agent plane is admitted as `/v1/opamp` is: the
      handshake's client certificate from the client CA, checked against the list.
    - The route answers only a certificate whose host an operator marked as a Gateway
      (`PUT /api/v1/hosts/{host}/gateway`,
      [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)). It
      answers any other `403`.
    - The body is JSON. It holds every certificate of the client CA that clause 28 revokes, by its
      own entry or a predecessor's. Each is named by the SHA-256 of its issuer's name and its
      serial, so the Gateway resolves no chain.
    - The body also holds a version that changes with every change to the list, carried as an
      `ETag`, so a fetch with `If-None-Match` is answered `304`.
    - With PostgreSQL the version is the list's one version in the database
      ([SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md)), the same on every
      instance. So another instance answers `304` to an `ETag` one instance gave.
    - Bootstrap certificates are not on it: a Gateway admits no bootstrap certificate.
    - The route is outside the OpenAPI document, as the package download is.
35. **One PKCS#11 token, named in `server.toml`.**
    - `[pkcs11]` names `module`, the path of the PKCS#11 library; `token_label`; and `pin_file`, a
      file that holds the user PIN.
    - Only the account that owns the PIN file and that file's group may read it. Only that
      account may write it. The same holds for `password_file`
      ([SRV-state-stores-contract-pair §24](SRV-state-stores-contract-pair.md)). A PIN file that
      others may read, or its group may write, fails startup naming it.
    - The PIN is never written into `server.toml` (clause 21).
    - The Server loads the module at startup through `cryptoki`. It keeps a pool of four sessions
      on the token, opened as they are needed. No setting changes the number.
    - PKCS#11 initialises a module once per process, so instances that share a process, as tests
      run them, share one `cryptoki` context.
    - A module that does not load, a token that is not found, or a PIN that is refused fails
      startup, naming the key.
36. **The token is optional, whichever store holds the records.** With `[pkcs11]` set, the
    configuration may name each key by its label; without it, by its file. `[database] store` does
    not decide it. A `key_label` while `[pkcs11]` is not set fails startup, naming both keys.
37. **The token signs; the Server builds.**
    - A PKCS#11 key implements `rcgen`'s `SigningKey`. The Server reads its public half from the
      token once.
    - Each signature is one `C_Sign` with `CKM_ECDSA` over the SHA-256 the Server computes. Its
      `r || s` is encoded as the DER `ECDSA-Sig-Value` X.509 asks for. That holds for every token
      key, because no ML-DSA key is on the token
      ([SEC-agent-plane-ml-dsa-chains §5](SEC-agent-plane-ml-dsa-chains.md)).
    - The Server makes the certificate's contents, its serial and its validity as with a key file.
    - The adapter sits behind the `CertificateSigner` port, and behind a signer port of the same
      shape for bootstrap certificates and audit checkpoints. A separate signing service may later
      take a port's place without a change to the use cases.
38. **The Server signs only what a use case justifies, and audits every signature.**
    - The Server signs a host certificate for a valid renewal proof, an approved enrolment request
      or a member's CSR on its own connection.
    - It signs a bootstrap certificate for an operator's request, and a checkpoint on the schedule
      of [SEC-append-only-audit-record §11](SEC-append-only-audit-record.md).
    - Every certificate signed with a token key writes the audit entry `pkcs11.signed`. The entry
      names the key's label as `key_label`, the certificate's `issuer` and `serial`, and as
      `use_case` the one that asked for it: `renewal`, `enrolment_approval`, `member_csr` or
      `bootstrap_issue`.
    - A checkpoint is its own signature's entry: it names the key and carries the signature, and
      no `pkcs11.signed` is written beside it.
    - The Server holds the entry's place in the record before it asks the token to sign, so without
      a record nothing is signed. The entry stands beside the entry the use case writes for its
      decision.
    - A signature made with a key file writes none.
39. **SoftHSM2 is the planned token, and says so.** The Server is built and tested against
    SoftHSM2. A hardware or cloud HSM is a change of `[pkcs11] module`, nothing else. SoftHSM2
    keeps its token in files on one host, so it serves the Server instances of that host alone
    (clause 41).
    - The module the `[pkcs11]` section loads is a library the operator has the Server load.
      [SEC-tls13-bounded-input-capped-waits §21](SEC-tls13-bounded-input-capped-waits.md) leaves
      such a library to the ADR that loads it. This clause decides that the module may open a
      connection of its own to a network HSM. It goes to the address the vendor's client
      configuration names, over the module's own TLS stack. The Server neither builds that
      connection nor sees it. That connection and the device's protection of it are the operator's.
    - When the module's `C_GetInfo` names `SoftHSM` as its manufacturer, the Server still starts.
      At every startup it then logs a warning that the keys have no hardware protection, and
      writes the audit entry `pkcs11.software_token`.
    - The Dev Container and the CI runner install SoftHSM2 for the tests, beside the packages they
      already install, within
      [NUC-container-hides-host-daemon](NUC-container-hides-host-daemon.md).
    - SoftHSM2 reads a configuration of its own, `softhsm2.conf`, from the path in `SOFTHSM2_CONF`
      or from `/etc/softhsm2.conf`. Its `directories.tokendir` names the directory that holds the
      tokens, encrypted under their PINs. The Server neither writes nor reads either. It loads the
      module, and the module finds its configuration as it always does.
    - In production `softhsm2.conf`, the token directory and the token's initialisation are the
      operator's, as an HSM's setup is. The token directory is the keys: it belongs in the backup,
      readable by the Server's account alone. A copy of it with the PIN file is a copy of every key
      on the token.
    - In the Dev Container and on the CI runner the project creates both. It creates a
      `softhsm2.conf` whose token directory lies outside the repository. It initialises a token for
      the tests, its PIN in a file beside it. Nothing of it is committed.
    - With a hardware or cloud HSM neither file exists; the vendor's client configures how the
      module reaches the device.
    - The Server's image carries no PKCS#11 module
      ([OPS-releases-glibc-floor-installers](OPS-releases-glibc-floor-installers.md)). An
      operator who runs the image with a token mounts the module into the container, with what it
      loads, and names its path in `[pkcs11] module`. With SoftHSM2 the operator also mounts its
      configuration, named by `SOFTHSM2_CONF`, and its token directory. A module that does not
      load in the container fails startup (clause 35).
40. **An existing fleet moves to new CA keys at its ordinary renewal.** A key file cannot be
    imported into a token without leaving a copy outside it.
    - So the move makes a new client CA on the token, with `opamp-fleetctl pki token-init` on the
      Server host.
    - For a transition, `client_ca_file` names the old and the new CA certificate. The handshake
      trusts both, and the Server signs every renewal with the new key.
    - The Server accepts a renewal proof when any CA in `client_ca_file` issued its certificate.
      So a host whose certificate the old CA signed renews to one the new key signs.
    - Once the last certificate the old CA signed has ended, the operator removes it from
      `client_ca_file`.
    - A new bootstrap CA takes the old one's place as
      [OPS-operator-program-fleetctl §12](OPS-operator-program-fleetctl.md) makes it.
41. **Instances that share the keys reach the same ones.** A key on the token is no file, so an
    instance whose CA keys are named by their labels need not be alone
    ([SRV-peer-is-host-or-certificate §2](SRV-peer-is-host-or-certificate.md)). Instances
    that sign with shared keys name the same labels on a token every one of them reaches. That
    token is a network HSM all of them reach, or one that the HSM's own replication keeps
    identical on each host.
    - SoftHSM2 keeps its token in files on one host, and the instances on that host may share it:
      that is redundancy of processes, not of hosts. Instances on several hosts need a network
      HSM, or no CA key on the Server at all, the certificates then being issued outside it. The
      Server cannot tell which host a token's files are on, so keeping a SoftHSM2 token's
      instances on its host is the operator's. The Server does not copy keys between tokens.
    - A certificate issued outside the Server is not in the register. Its first renewal by the
      Server lands under the Host derived from its issuer and serial. The Host its SAN names does
      not count (the human, 2026-12-05;
      [SEC-bootstrap-certificates-and-enrolment §11](SEC-bootstrap-certificates-and-enrolment.md)).
    - [SEC-append-only-audit-record §16](SEC-append-only-audit-record.md) decides the audit key's
      label, which every instance on one database names alike.

**Out of scope:**

- per-Agent identity beyond the host;
- an opt-in strict mode binding certificate subject to `instance_uid` where Gateway Mode and
  re-keying are off;
- proxying a CSR to an external CA (it would sit behind `[client_ca]`);
- how an installer obtains and writes the bootstrap certificate, and the view of the pending
  requests in the bundled UI, which
  [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)
  decides;
- counting failed TLS handshakes, and the `Unavailable` answer of an overloaded Server, which
  belong to the connection caps;
- Bearer tokens on the Operator plane (an additive key);
- enrolment by a token, which [SEC-enrolment-by-token](SEC-enrolment-by-token.md) decides;
- binding the issued certificate to the `instance_uid` (the certificate proves membership and its
  host, not an Agent's identity);
- the Client putting its `instance_uid` into its own CSR;
- claims in CSR extensions other than the SAN;
- CRL and OCSP for third parties;
- what a Gateway does with the list ([CLT-modes-and-gateway](CLT-modes-and-gateway.md));
- shortening certificate validity;
- a revocation view in the bundled UI;
- the audit record of revocations and of the sessions they end, and the audit key with its
  checkpoints and the export, which
  [SEC-append-only-audit-record](SEC-append-only-audit-record.md) decides;
- the server CA's key and the package signing key, which stay offline with the operator;
- the TLS listener's own key;
- a separate signing service behind the signer port;
- keys on the Client.

## Alternatives considered

- **A fleet credential as a second required proof beside the client certificate.** Rejected. It
  is one value for every host, so it proves that a peer belongs to the fleet, never which host or
  Agent it is. Every host keeps it in clear beside its private key, so whoever takes a host takes
  both proofs at once. Behind a terminating Gateway a credential every Agent shares does not tell
  one Agent from another either. It would cost a configuration section on both ends, a secret in
  clear in `supervisor.toml`, its rotation through connection-settings offers, its revocation by
  hash, and a Gateway pool partitioned by the credential each peer presented. The certificate
  gives everything it gives.
- **The credential optional, checked when configured.** Rejected: two admission paths to test and
  document, and every piece of machinery the credential needs stays in the tree for a proof that
  still identifies nobody.
- **Per-Agent or per-group credentials.** Rejected: identity management that brushes against the
  authorization and tenancy non-goal, beside a certificate that is already per host, short-lived
  and renewed without an operator.
- **Removing a leftover `[auth]` section at install, or refusing the file there.** Rejected:
  `install` never rewrites a file that exists
  ([CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)), and refusing the
  section would stop a self-updated Client, whose file still has it, from connecting on a host
  nobody watches.
- **Refusing a leftover `[auth]` on the Client at startup**, as the Server does. Rejected: a Client
  updated by the Server starts with the old file and nobody at the host, so the whole fleet would
  stop at once. A section that is ignored weakens nothing.
- **Ignoring a leftover `[auth]` on the Server too.** Rejected: an operator is present at a Server
  upgrade, and a section that silently does nothing would make that operator believe the fleet
  still needs the credential.
- **Refusing to start while a credential entry is on the persisted list.** Rejected: the entry
  names nothing the Server still accepts, so it guards nothing, and a Server that will not start
  after an upgrade would shut out the whole fleet for no gain in security.
- **A bootstrap token in a header instead of a bootstrap certificate.** Rejected: the token rides
  in HTTP, so the handshake would have to admit peers without a certificate. A listener has one
  client-certificate rule, so that means an optional certificate for the whole Agent plane or a
  third listener for enrolment. A token for the whole fleet has to be distributed exactly as the
  bootstrap certificate is. The human later chose the third listener, with a token per host
  ([SEC-enrolment-by-token](SEC-enrolment-by-token.md)).
- **A single-use token per host instead of the window and the approval.** Issuing the token would
  be the approval, and automation would fetch one per host. Not chosen: the handshake would again
  admit peers without a certificate, every host would need a secret of its own delivered to it, and
  a token intercepted on the way enrols a stranger unseen, where an approval shows the operator the
  key's fingerprint. It stays open as a follow-up.
- **Optional proofs, required only by being configured.** An open default is convenient in a lab
  and admits anyone wherever an operator forgot a section. The specification puts security before
  convenience and asks for a refusal that names the setting.
- **Warning instead of refusing an exposed Operator plane.** A warning is read after the plane has
  been reachable; the specification asks for a refusal.
- **A bootstrap certificate from the client CA.** It is indistinguishable from an issued one at the
  handshake, so no approval can be asked of it and every leaked bootstrap pair is a member.
- **Approval without a window.** A pending queue that accepts requests at any time is a standing
  invitation. A window that closes by itself bounds both the queue and an operator's attention.
- **An enrolment queue whose requests outlive their window.** A request would stay pending after
  the window it was made in closed. The queue is persisted with the window's end
  ([SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md)), and a closing window
  expires every request in it.
- **A download listener of its own instead of a certificate on the download.** A third listener
  serving artifacts to anyone who reaches it, where the Agent plane's handshake already proves the
  peer.
- **Rejecting a report whose `sequence_num` regresses.** An Agent restart legitimately resets it,
  and a forger can imitate a restart; it authorizes nothing.
- **Operator-provisioned certificates only, no CSR flow.** It leaves every host's certificate to be
  created, delivered and renewed by hand, the errand the specification exists to remove. It
  survives as the first source of clause 7.
- **The Server hands out certificate and private key.** Every Agent's key would exist on the
  Server, travel the wire and sit in its storage, and one compromised Server would yield the
  fleet's identities. The specification forbids handing a host the private key of its client
  certificate.
- **Binding the certificate subject to `instance_uid`, or trust-on-first-use pinning of the two.**
  A re-key, a renewal or an Agent moving between Gateways would read as impersonation, and one
  Gateway certificate legitimately carries many UIDs.
- **Plaintext operator passwords accepted with a warning.** The secret stays in backups and diffs,
  and a warning is read after the file has travelled; the specification asks for a refusal.
- **SHA-256 for Basic passwords.** A person's password falls to a dictionary run against a leaked
  fast hash in minutes.
- **Operator passwords only by file reference, unhashed.** It moves the secret out of
  `server.toml` but leaves it usable wherever that file travels; a hash is useless to whoever reads
  it.
- **Pluggable authenticators (OIDC, JWT, external IdP).** A validator can be added behind the
  Operator plane's seam later.
- **A login page with a session cookie on the Operator plane.** A session store, logout, cookie
  policy and CSRF protection inside a Server whose UI is an operational page; Basic gives the same
  browser experience for none of it.
- **Bearer only on the Operator plane.** A browser cannot send one without JavaScript holding a
  token, which drags the UI into session management.
- **Leaving operator authentication to a reverse proxy.** A property depending on a component this
  project neither ships nor tests.
- **Stripping a mismatched `instance_uid` claim and signing anyway.** Rejected: it does not meet the
  Baseline's MUST, and a peer that made a false claim learns nothing about why its identity does
  not hold.
- **Recognising a claim only in one agreed field, such as a `urn:uuid:` SAN.** Rejected: the
  Baseline names no field, and a peer that put its `instance_uid` in the common name would pass
  unchecked.
- **Recognising any 32 hex digits as a claim.** Rejected: key fingerprints and hashes take that
  form, and a descriptive subject carrying one would be refused for nothing.
- **Leaving the claim check undone.** Rejected: the MUST is conditional but unmet without it, and
  the cost is a parser over values the Server already reads.
- **A maximum session age instead of, or beside, targeted closing.** Rejected. A fixed age closes
  every session of the fleet on a clock, a reconnect storm's worth of handshakes for sessions whose
  proofs are fine, and still leaves a revoked one running until the age is reached. The
  certificate's own `not_after` is the bound that already exists and costs a healthy fleet nothing
  (clause 33).
- **Revocation by serial alone, without the renewal chain.** Rejected: a host that renewed shortly
  before the revocation keeps a valid certificate, and the operator has to revoke the successor
  they cannot see. The register costs one small entry per issued certificate, dropped on expiry.
- **Revocation by public key fingerprint.** Rejected: renewal changes the key, so it has the same
  hole as serial alone, and an operator reading a certificate with `openssl x509` sees the serial,
  not a key hash.
- **Naming the issuer by its distinguished name as text.** Rejected: RFC 4514 reverses the order
  of the parts and escapes commas, OpenSSL's default form does neither, and a parser's form is a
  third. A revocation typed in one would silently miss a certificate stored in another. The Server
  has two CAs at most, so their role names them without ambiguity.
- **Linking a renewal to the presented certificate only when the message names the Agent that
  holds it.** Rejected: the `instance_uid` a message names is self-asserted, so one message naming
  another value would lift a renewal out of its chain. Linking always revokes too much behind a
  Gateway, never too little.
- **Dropping a register entry at its own expiry.** Rejected: the revocation of an expired
  certificate would go with it, and a renewal of that certificate would be admitted again.
- **Revocation by Agent, from the fleet view.** Rejected as the primitive: `instance_uid` is
  self-asserted and re-keyable, and behind a Gateway the Server sees only the Gateway's
  certificate. It may come later as a convenience on top of clause 27, using the register's
  `instance_uid`.
- **CRL or OCSP.** Rejected: both serve relying parties other than the issuer. Here the issuer is
  the only relying party, and an online responder would be infrastructure guarding nothing extra.
- **Distributing the list to Gateways through a custom message.** Rejected: a `CustomMessage` is
  `[Development]` in the Baseline and not implemented here, and it would tie the list to an Agent's
  session rather than to the Gateway as a host. A route of its own on the plane the Gateway
  already reaches carries it with the admission that plane already has.
- **The list for every member, not only marked Gateways.** Rejected: only a Gateway acts on it, and
  every member able to fetch it would learn which certificates of the fleet were withdrawn.
- **Ending a session by a re-authentication the Server sends unasked.** Rejected: the Baseline has
  no message for it, and the specification forbids a private side channel.
- **A Gateway that trusts the fleet's client CA alone, and enrolment only directly against the
  Server.** A host that only a Gateway reaches would then join only with a client certificate an
  operator provisions, while G-15 asks that it enrol through the Gateway. A Gateway that holds the
  bootstrap CA's certificate admits an enrolling peer and relays its one CSR, and the Server
  decides that enrolment as any other ([CLT-modes-and-gateway §24](CLT-modes-and-gateway.md);
  clauses 11 and 20).
- **A revocation that reaches the sessions of one Server process alone, and a revocation list
  whose `ETag` is that process's own.** It holds while one Server instance holds every session.
  Where several instances serve one fleet
  ([SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md)), a session another
  instance holds would outlive the revocation, and a Gateway that fetches the list from another
  instance would download it again for an unchanged list. Rejected; clauses 32 and 34 reach every
  instance and give the list one version in the database.
- **The CA keys as key files alone.** `[client_ca] key_file` and `[enrolment]
  bootstrap_ca_key_file`, PKCS#8 PEM read unattended, are the simplest form and need no library
  beside the Server. It holds for one Server whose host and backups nobody else reads. But whoever
  reads the file once can mint members unseen until the CA is replaced, and several instances
  would each hold a copy. Rejected as the only form; a key file stays one of the two (clauses 8,
  17 and 36).
- **PKCS#11 required for every installation.** One signing path to test, but every Server that
  runs as a single instance would install and run at least SoftHSM2 for a key that sits on the
  same host either way. Rejected; it stays an option.
- **PKCS#11 required with the PostgreSQL store.** One Server on PostgreSQL keeps its key on one
  host as a Server on files does; the database does not make a key file more exposed. What needs
  shared keys is several instances, and
  [SRV-peer-is-host-or-certificate §2](SRV-peer-is-host-or-certificate.md) makes an instance
  with a CA key file the only one. Rejected.
- **Encrypted key files with a passphrase from a file.** It protects a backup, but the passphrase
  sits on the same host as the file, and every instance holds both. Rejected.
- **A separate signing service from the start.** It would check each justification against the
  database itself and survive a compromised Server, but it is a second process to run and secure,
  with its own transport and admission. The signer port keeps it possible. Rejected.
- **A cloud KMS API instead of PKCS#11.** It binds the Server to one provider's API and SDK.
  PKCS#11 is what HSMs, cloud HSM services and SoftHSM2 all speak. Rejected.
- **Importing the existing key files into the token.** It keeps every issued certificate valid,
  but the key has existed outside the token and may exist there still. Rejected; a new CA with a
  transition costs one renewal cycle (clause 40).
- **A hardware HSM from the start.** It protects the key in hardware, but every developer and CI
  run would need one, and the interface is the same as SoftHSM2's. Rejected for the first step.
- **SoftHSM2 refused in production.** It would force hardware on every installation that wants a
  token, including those whose operator accepts a software token for its other properties: keys
  that the Server cannot read and that no file copy carries. Rejected; the warning and the audit
  entry make the choice visible.
- **`cryptoki`'s alternatives** (`pkcs11`, `rust-pkcs11`). Older wrappers, unmaintained or with
  raw bindings only. Rejected for `cryptoki`.

- **`bootstrap_ca_file` required in every `[enrolment]`.** The record this one replaced chose it
  on 2026-11-08, when `[enrolment]` held the bootstrap CA alone. Its handshake trusted the
  bootstrap CA while `[enrolment]` was set, and on 2026-12-08 the human kept the key required and
  recorded the cost as a backlog entry. It did not stand once enrolment by token shared the
  section: a fleet that enrols by token trusts a root in every Agent-plane handshake that no host
  of it uses (Q-1). Rejected on 2026-12-09.
- **A section of its own for enrolment by token,** beside `[enrolment]`. Rejected by the human on
  2026-12-09: it separates the two ways more plainly, but moves `token_listen` and
  `max_pending_per_bootstrap`, which both ways share, and changes the configuration of every
  installation that enrols by token today.
- **`404` for `POST /api/v1/bootstrap-certificates` without a bootstrap CA,** as a route that does
  not exist. Rejected by the human on 2026-12-09: it tells the operator nothing about why, while
  the `409` for a missing key already names the setting to add.
- **A key setting without `bootstrap_ca_file` warned about and ignored.** Rejected by the human on
  2026-12-09: a key without its certificate is a mistake in the configuration, and every other
  check of clause 17 refuses startup and names the setting.

## Sources / Prior art

- [OpAMP specification](https://github.com/open-telemetry/opamp-spec/blob/main/specification.md) —
  authentication MAY, `401` MUST; the client-certificate CSR flow, its `BadRequest` MUST, its
  restriction to the OpAMP connection, the bootstrap certificate, and the "header-based
  authorization … and optionally also client-side certificates" layering; `instance_uid` chosen by
  the Agent and assignable by the Server; throttling with `retry_info` and `Retry-After`.
- The vendored Baseline schema: `TLSCertificate`, `ConnectionSettingsRequest`.
- [`opamp-go`
  `StartSettings`](https://github.com/open-telemetry/opamp-go/blob/main/client/types/startsettings.go)
  — static `Header` and per-request `HeaderFunc`.
- The Collector's
  [`opampextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/opampextension),
  [`basicauthextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/basicauthextension)
  and
  [`bearertokenauthextension`](https://github.com/open-telemetry/opentelemetry-collector-contrib/tree/main/extension/bearertokenauthextension)
  — the ecosystem's static Basic and Bearer building blocks.
- [RFC 7617](https://datatracker.ietf.org/doc/html/rfc7617) (Basic),
  [RFC 9110 section 11](https://datatracker.ietf.org/doc/html/rfc9110#name-http-authentication)
  (`401`, `WWW-Authenticate`, `realm`),
  [RFC 6585 section 4](https://datatracker.ietf.org/doc/html/rfc6585#section-4) (`429`) and
  [RFC 9110 section 10.2.3](https://datatracker.ietf.org/doc/html/rfc9110#name-retry-after)
  (`Retry-After`).
- [`constant_time_eq`](https://crates.io/crates/constant_time_eq).
- [OWASP Password Storage Cheat
  Sheet](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html),
  *Argon2id*: "m=19456 (19 MiB), t=2, p=1" as the minimum configuration; [RFC
  9106](https://www.rfc-editor.org/rfc/rfc9106) (Argon2); the RustCrypto
  [`argon2`](https://crates.io/crates/argon2) crate and the [PHC string
  format](https://github.com/P-H-C/phc-string-format/blob/master/phc-sf-spec.md).
- [rcgen](https://docs.rs/rcgen/latest/rcgen/struct.CertificateSigningRequestParams.html) and its
  [feature flags](https://lib.rs/crates/rcgen/features); [`ring`'s
  build](https://docs.rs/crate/ring/latest);
  [`reqwest::tls::Identity`](https://docs.rs/reqwest/latest/reqwest/tls/struct.Identity.html)
  (`from_pem` under rustls takes key and certificate in one buffer);
  [`RustlsConfig::from_config`](https://docs.rs/axum-server/latest/axum_server/tls_rustls/struct.RustlsConfig.html)
  and the [`axum-server-mtls`](https://lib.rs/crates/axum-server-mtls) pattern for carrying the peer
  certificate into request extensions; rustls'
  [`WebPkiClientVerifier`](https://docs.rs/rustls/latest/rustls/server/struct.WebPkiClientVerifier.html)
  without `allow_unauthenticated`.
- [Kubernetes
  `certificates.k8s.io`](https://kubernetes.io/docs/reference/access-authn-authz/certificate-signing-requests/)
  and [`client-go` certificate
  rotation](https://github.com/kubernetes/client-go/blob/master/util/certificate/csr/csr.go) — local
  key, submitted CSR, bootstrap identity distinct from the issued one, renewal before expiry, and a
  pending request approved or denied by an operator.
- Shared-CA service meshes — a client CA proves membership, not per-caller identity, unless an
  identity document (SPIFFE SVID) is layered on.
- [Prometheus web configuration](https://prometheus.io/docs/prometheus/latest/configuration/https/),
  [Alertmanager](https://prometheus.io/docs/alerting/latest/configuration/), [Traefik's
  dashboard](https://doc.traefik.io/traefik/operations/dashboard/) — Basic in front of an
  operational UI;
  [Grafana](https://grafana.com/docs/grafana/latest/setup-grafana/configure-security/) and
  [BindPlane](https://docs.bindplane.com/) — session logins where the UI is the product.
- OpAMP specification v0.20.0, *Using instance_uid in the CSR* and *Revoking Access*
  ([opamp-spec](https://github.com/open-telemetry/opamp-spec/blob/v0.20.0/specification.md)).
- [RFC 9562 section 4](https://www.rfc-editor.org/rfc/rfc9562#section-4): the UUID string
  representation and the `urn:uuid:` namespace.
- [`HARDENING.md`](../HARDENING.md), *What already holds*: the entries on the certificate in the
  handshake and enrolment by approval, on a CSR's claim to an `instance_uid`, on the credential in
  `server.toml` and the Basic password's hash, on revocation, and on the audit record.
- [RFC 5280 section 4.1.2.2](https://www.rfc-editor.org/rfc/rfc5280#section-4.1.2.2): a serial is a
  positive integer of at most 20 octets, unique per issuer.
- [RFC 6455 section 7.4.1](https://www.rfc-editor.org/rfc/rfc6455#section-7.4.1): close code
  `1008`, *"an endpoint is terminating the connection because it has received a message that
  violates its policy"*.
- Kubernetes has no client-certificate revocation and relies on short lifetimes and rotation
  ([kubernetes#46287](https://github.com/kubernetes/kubernetes/issues/46287), [kubelet certificate
  rotation](https://kubernetes.io/docs/tasks/tls/certificate-rotation/)) — the position of admission
  without a revocation list, and the gap this closes.
- The working note "server split", sections D3 and D9, recorded outside the ADRs: the target of
  the CA keys on a token, and a separate signing service left for later.
- [`cryptoki`](https://docs.rs/cryptoki/0.12.1/cryptoki/) 0.12.1
  ([repository](https://github.com/parallaxsecond/rust-cryptoki)), Apache-2.0: `Pkcs11::new` loads
  the module at runtime through `libloading` from pre-generated bindings, so no `bindgen` and no
  system header enter the build; `Mechanism::EccKeyPairGen`, `Mechanism::Ecdsa` and
  `Mechanism::EcdsaSha256`; `Info::manufacturer_id` from `C_GetInfo`.
- `rcgen` 0.14.10 (the version in `Cargo.lock`): the `SigningKey` and `PublicKeyData` traits in
  `src/key_pair.rs`, and `Issuer::new(params, signing_key)` for any `SigningKey`.
- [PKCS #11 Specification Version
  3.1](https://docs.oasis-open.org/pkcs11/pkcs11-spec/v3.1/pkcs11-spec-v3.1.html)
  (OASIS): `CKA_EXTRACTABLE`, `CKA_SENSITIVE`, `CKM_ECDSA` and its `r || s` signature format.
- [SoftHSM2](https://github.com/softhsm/SoftHSMv2), which reports `SoftHSM` as its manufacturer.
- RFC 5480 and RFC 5758: the DER `ECDSA-Sig-Value` an X.509 signature carries.
- The code as it stands: `CertificateSigner` in `crates/fleet-server/src/trust/signing.rs`, the
  local CA in `crates/fleet-server/src/trust/ca.rs`, bootstrap issuance in
  `crates/fleet-server/src/trust/bootstrap.rs`, key generation in `crates/fleet-tools/src/pki.rs`.
- Read on 2026-12-09 at `c28797340`: `EnrolmentConfig` in `crates/fleet-server/src/config.rs`,
  `server_tls` and `Issuers::classify` in `crates/fleet-server/src/listeners/tls.rs`, and the
  bootstrap key in `crates/fleet-server/src/main.rs`.
- The backlog entry *A fleet that enrols by token alone still needs a bootstrap CA*, recorded on
  2026-12-08, which this record closes.

## Consequences

- Positive: G-17 holds for every configuration — an encrypted channel, a peer proved in the
  handshake by a certificate this project issues and renews, and no configuration that admits a
  peer without one.
- Positive: a configuration that would weaken admission fails loudly at startup, naming the
  setting, never silently as an open endpoint.
- Positive: the trust model is explicit — one fleet is one trust domain — and the Operator plane
  can be exposed to a network only behind TLS and a password.
- Positive: a copy of `server.toml` admits no host and signs in no operator.
- Positive: a peer without a certificate dies in the handshake, before any handler parses a byte
  of its request; the route check is a second line rather than the only one.
- Positive: no secret for the Agent plane exists anywhere. Nothing in `supervisor.toml` admits a
  host, and the Client holds no credential in clear; its only secret is the private key, which
  never leaves it.
- Positive: no machinery for a fleet credential exists — no Agent plane `[auth]`, no
  `hash-credential --bearer`, no credential in connection-settings offers
  ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)), no
  revocation by hash (clause 29), no audit events for one
  ([SEC-append-only-audit-record](SEC-append-only-audit-record.md)), and no Gateway pool
  partitioned by credential ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)).
- Positive: a compromised host reports only for its own Agents and holds at most three valid
  certificates; it cannot take over another host's Agent record or its renewals.
- Positive: the Baseline's conditional MUST on `instance_uid` in the CSR is met; a peer cannot ask
  for a certificate in another Agent's name; nothing changes for this project's Client.
- Positive: an operator can eject a host within seconds, not within a certificate's lifetime; a
  stolen bootstrap certificate can be withdrawn; a session cannot outlive its certificate.
  Validity can be shortened on evidence rather than as the only defence. The list holds one kind
  of entry, and no revocation shuts out the whole fleet at once.
- Positive: where the token is used, Q-1 rests on a key no one can copy. A stolen backup, disk
  image or database dump holds no CA key.
- Positive: the Server is written against PKCS#11 once; SoftHSM2 now and a hardware HSM later
  differ in configuration only.
- Negative / trade-offs: one proof. A stolen certificate and key admit until the certificate is
  revoked or expires.
- Negative / trade-offs: behind a Gateway the Server relies on the Gateway's handshake for the
  peers it carries. A compromised Gateway, or a compromised peer behind one, can poison the record
  of any Agent behind a Gateway. Accepted within one fleet; it is not a cross-fleet or
  unauthenticated exposure.
- Negative / trade-offs: a Server refuses to start while `server.toml` keeps `[auth]` or a
  credential key in `[connection_offer]`
  ([SEC-connection-settings-never-plaintext](SEC-connection-settings-never-plaintext.md)). An
  operator tool that posts `{"credential": …}` is answered `400`.
- Negative / trade-offs: an operator marks each Gateway by hand; until then the first Agents it
  carries bind to the Gateway's host, and the mark is the remedy.
- Negative / trade-offs: the Server is a CA, and its signing key can mint fleet members.
- Negative / trade-offs: no lab runs without setup. Every Server needs TLS material and a client
  CA, and every Client a certificate.
- Negative / trade-offs: an expired certificate locks a host out. A Client switched off longer than
  its validity comes back unable to connect. Recovery is the operator's — delete its stored pair so
  it presents a bootstrap certificate, open a window, approve its request — and is written in the
  manual.
- Negative / trade-offs: a bootstrap certificate still has to be distributed, mitigated by it
  opening nothing without a window and an approval.
- Negative / trade-offs: every first enrolment needs an operator at the API while a window is
  open; a request nobody approves expires with the window.
- Negative / trade-offs: throttling counts by IP address, so hosts behind one NAT or one Gateway
  share a count, and one misconfigured host can put its neighbours into back-off.
- Negative / trade-offs: a Gateway whose client CA names the bootstrap CA would turn enrolment
  through it into automatic issuance; the Server cannot see this, and the rule lives in the
  Gateway's configuration and the manual.
- Negative / trade-offs: browsers cache Basic credentials and offer no clean logout.
- Negative / trade-offs: a descriptive subject that happens to contain a canonical UUID other than
  the sender's is refused. An operator who names hosts after UUIDs must name them after the
  Agent's own.
- Negative / trade-offs: the Server keeps two persisted stores and a check per admission; the
  register grows with the fleet times its renewals within one validity period. Behind a Gateway a
  revocation takes effect when the Gateway next fetches the list, and a Gateway needs its host
  marked before it admits anyone; the list is the only way the Server's revocation of a downstream
  certificate reaches that Agent.
- Negative / trade-offs: the register's bounds turn an admitted member that loops CSRs into a
  refusal of renewals within its chain, and a host holds at most three valid certificates. A
  downstream Agent that renews with a proof renews in its own chain and host. One without a proof
  renews in the Gateway's, and can stop renewal for the Gateway and every Agent it carries until
  the certificates it obtained expire. The bounds keep the damage to one chain and away from
  enrolment.
- Negative / trade-offs: an installation that uses the token needs SoftHSM2 or an HSM, a PIN file,
  and a CA move at its first switch, which costs one renewal cycle with two trusted CAs.
- Negative / trade-offs: a C library loaded at runtime, the PKCS#11 module, runs inside the
  Server's process, and `cryptoki` is a dependency for `cargo-deny`.
- Negative / trade-offs: every signature waits for the token; a slow or unreachable HSM delays or
  refuses renewals and enrolments, and the Server reports it as it reports any signing error.
- Negative / trade-offs: a compromised Server can still have the token sign while it runs; the
  audit entries of clause 38 and the export of
  [SEC-append-only-audit-record §15](SEC-append-only-audit-record.md) are what show it afterwards.
- Positive: a fleet that enrols by token alone trusts the client CA alone on the Agent plane; no
  bootstrap CA it does not use can be lost or misused (Q-1).
- Negative / trade-offs: an operator who enrols by token and later wants bootstrap certificates
  too adds `bootstrap_ca_file` and restarts the Server; the Gateways that relay enrolment by
  bootstrap certificate need its public certificate too
  ([CLT-modes-and-gateway](CLT-modes-and-gateway.md)).
- Negative / trade-offs: a fleet without a bootstrap CA whose members hold certificates below an
  intermediate of the client CA loses them at the upgrade until it lists the intermediate in
  `client_ca_file`.
- Follow-ups: the operator manual's `[enrolment]` examples, which show `bootstrap_ca_file` beside
  `token_listen`, and a configuration example of a fleet that enrols by token alone.
- Follow-ups: the bootstrap CA's end that
  [OPS-operator-program-fleetctl §21](OPS-operator-program-fleetctl.md) reads and warns about holds
  only where `bootstrap_ca_file` is set.
- Follow-ups: a strict per-Agent identity mode; an external-CA
  backend; running the `instance_uid` claim check against opamp-go in the interoperability suite.
- Follow-ups: revocation by Agent as a convenience in the bundled UI; shortening certificate
  validity once renewal is proven; bounding issuance per Agent rather than per chain, which needs a
  per-Agent identity this decision leaves out.
- Follow-ups: a separate signing service behind the signer port; a glossary entry for the HSM and
  the token.

## Enforcement

Where a test below also covers a clause another ADR carries, that ADR is named beside it.

- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  - `an_auth_section_is_refused_at_startup` (clause 1);
  - `the_client_ca_is_required_at_startup` (clauses 5, 17);
  - `an_enrolment_section_needs_a_bootstrap_ca_or_a_token_listener` and
    `a_bootstrap_ca_key_without_its_certificate_is_refused` (clause 17), added with this record;
  - `rest_auth_verifies_its_hashes_and_carries_the_basic_challenge`,
    `an_unusable_rest_auth_section_is_rejected`,
    `the_operator_plane_requires_authentication_off_the_loopback` (clause 13);
  - `a_server_without_tls_is_refused_at_startup` (clause 15);
  - `a_plaintext_credential_is_refused_naming_its_entry`, which holds the Basic cases alone, and
    `a_weak_argon2id_hash_is_refused` (clause 21).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  - `a_member_is_admitted_on_its_certificate_alone` and `an_authorization_header_is_ignored`, over
    both transports (clauses 1, 6);
  - `a_client_certificate_is_required_in_the_handshake_on_the_agent_plane` (clauses 5, 18);
  - `a_csr_is_answered_with_an_issued_certificate`,
    `a_csr_to_a_server_that_signs_nothing_is_a_bad_request` (clause 8);
  - `a_bootstrap_ca_sharing_its_subject_with_the_client_ca_is_refused` (clause 17);
  - `without_a_bootstrap_ca_a_bootstrap_certificate_fails_the_handshake` and
    `without_a_bootstrap_ca_issuing_one_answers_409_naming_the_setting` (clauses 5, 17), added
    with this record;
  - `without_a_bootstrap_ca_a_certificate_below_an_intermediate_fails_admission` (clauses 6, 17),
    added with this record;
  - `a_bootstrap_certificate_is_refused_outside_an_enrolment_window` (clauses 9, 19; the enrolment
    connection,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  - `an_enrolment_request_waits_for_an_operator_and_is_issued_on_approval` (clauses 4, 18; the
    window, [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md); the enrolment
    connection and the pending list,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  - `a_rejected_request_is_refused_and_closing_the_window_shuts_enrolment` (the window,
    [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md); the enrolment
    connection,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  - `an_unknown_request_is_not_approved_and_is_rejected_before_it_arrives` (the pending list,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  - `repeated_failures_from_one_address_are_throttled`,
    `the_operator_plane_counts_its_failures_in_a_table_of_its_own` (clause 19);
  - `an_operator_sees_each_host_and_can_mark_a_gateway` (the host and its mark,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
-
  [`crates/fleet-server/src/operator_plane/credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs):
  `a_basic_password_is_verified_against_its_argon2id_hash`,
  `an_unknown_user_costs_the_same_verification`, `a_basic_verification_is_remembered_and_bounded`,
  `password_hashes_are_bounded_and_off_the_async_workers`,
  `the_comparison_hash_matches_the_costliest_user` (clause 2).
- [`crates/fleet-server/src/trust/throttle.rs`](../../crates/fleet-server/src/trust/throttle.rs):
  `attempts_under_way_count_and_a_slash_64_is_one_peer` (clause 2);
  `a_peer_that_fails_too_often_waits_out_the_back_off`, `a_full_table_keeps_an_address_in_back_off`,
  `the_table_is_bounded_and_drops_the_oldest` (clause 19).
- [`crates/fleet-server/src/main.rs`](../../crates/fleet-server/src/main.rs):
  `hash_credential_hashes_a_basic_password_alone` (clause 21).
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `a_leftover_auth_section_is_ignored_with_a_notice` (clause 3);
  [`crates/fleet-agent/src/config/file.rs`](../../crates/fleet-agent/src/config/file.rs):
  `admission_needs_a_client_identity_and_nothing_else` (clause 5).
- [`crates/fleet-server/src/listeners/tls.rs`](../../crates/fleet-server/src/listeners/tls.rs):
  `a_certificate_not_issued_by_the_client_ca_only_enrols` (clauses 6, 17; the enrolment connection,
  [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
- [`crates/fleet-server/src/trust/enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
  `the_window_is_closed_by_default_and_bounded`, `closing_the_window_expires_every_request` (the
  window, [SRV-state-stores-contract-pair §8](SRV-state-stores-contract-pair.md));
  `a_request_waits_for_an_operator_and_is_answered_once_decided`, `the_queue_is_bounded` (the
  enrolment connection and the pending list,
  [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
- [`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
  - `signs_a_request_into_a_certificate`, `the_request_cannot_dictate_the_certificates_powers`,
    `refuses_a_request_that_does_not_parse` (clause 8; the issued certificate's subject,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  - `a_renewal_proof_names_the_certificate_and_its_host` (the host,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md); the
    renewal proof, [CLT-modes-and-gateway](CLT-modes-and-gateway.md));
  - `a_canonical_uuid_anywhere_in_a_value_is_a_claim`, `hex_without_hyphens_is_no_claim`,
    `a_san_is_read_for_claims`, `a_claim_in_a_bmp_or_universal_string_is_read` (clauses 22, 23);
  - `two_certificates_from_one_key_have_two_serials` (clause 26).
- [`crates/fleet-server/src/fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs):
  `a_host_cannot_report_for_another_hosts_agent` (clause 12; the host,
  [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
-
  [`crates/fleet-agent/tests/certificate_renewal_e2e.rs`](../../crates/fleet-agent/tests/certificate_renewal_e2e.rs):
  `a_client_renews_each_certificate_before_it_expires` (clauses 8, 10; the renewal proof,
  [CLT-modes-and-gateway](CLT-modes-and-gateway.md)).
- [`crates/fleet-agent/src/connection/csr.rs`](../../crates/fleet-agent/src/connection/csr.rs):
  `a_client_without_a_certificate_asks_and_keeps_its_key` (clause 8; the enrolment connection,
  [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  `the_private_key_is_written_owner_only`, `an_issued_certificate_becomes_the_identity`,
  `a_certificate_without_a_pending_key_is_refused` (clause 7);
  `a_certificate_in_its_renewal_window_is_requested_again` (clause 10).
-
  [`crates/fleet-agent/tests/packages_download.rs`](../../crates/fleet-agent/tests/packages_download.rs):
  `the_client_certificate_goes_to_the_servers_origin_alone` (clause 18).
- [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs):
  `a_downstream_agent_with_a_certificate_reaches_the_server_over_tls`,
  `a_downstream_peer_without_a_certificate_is_refused` (clause 11).
- [`crates/fleet-server/tests/rest_auth.rs`](../../crates/fleet-server/tests/rest_auth.rs):
  `a_request_without_credentials_is_answered_401_with_a_basic_challenge`,
  `the_configured_operator_reaches_the_api`, `the_ui_and_the_api_docs_are_guarded_too`,
  `the_agent_plane_is_untouched_by_the_operator_credential` (clauses 13, 16);
  [`crates/fleet-server/tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs):
  `a_cross_site_state_changing_post_is_refused` (clause 14).
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs), the
  claim check: `a_csr_claiming_another_instance_uid_is_a_bad_request`,
  `a_csr_claiming_its_own_instance_uid_is_signed`, `a_csr_claiming_nothing_is_signed_as_before`,
  and `an_enrolment_csr_claiming_another_instance_uid_never_reaches_the_queue` (clauses 24, 25).
-
  [`crates/fleet-server/src/trust/revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  - `a_host_is_bounded_and_speaks_only_for_its_own_agents` (the host,
    [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md));
  - `a_revocation_follows_every_renewal` (clause 28);
  - `the_list_survives_a_restart_and_can_be_lifted` (clause 30; the persisted list,
    [SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md));
  - `a_renewal_stays_revoked_after_its_revoked_ancestor_expires` (clause 28; the persisted list,
    [SRV-state-stores-contract-pair §10](SRV-state-stores-contract-pair.md));
  - `the_list_and_the_register_are_bounded`,
    `an_expired_register_entry_is_dropped_with_its_revocation` (the register and the persisted
    list, [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)).
-
  [`crates/fleet-server/src/stores/fs/revocation.rs`](../../crates/fleet-server/src/stores/fs/revocation.rs):
  - `the_ledger_survives_a_reopen` (the register and the persisted list,
    [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
  - `a_persisted_credential_entry_is_dropped_on_load` (clause 29): a list holding a credential
    entry beside a certificate entry loads with the certificate entry alone. It is written back
    without the credential entry, and the drop is logged.
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs),
  revocation:
  - `a_revoked_certificate_is_refused_on_both_transports_and_the_download` (clauses 27, 30, 31),
    which also asserts that the `401` carries no `WWW-Authenticate` header;
  - `a_revocation_closes_the_session_it_concerns_and_no_other` (clause 32);
  - `a_session_is_closed_when_its_certificate_expires` (clause 33);
  - `a_revocation_reaches_a_certificate_renewed_before_it` (clauses 26, 28; the register,
    [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md));
  - `a_revocation_names_its_issuer_by_role_whatever_the_issuer_is_called` (clause 27);
  - `a_csr_for_another_agent_still_descends_from_the_presented_certificate` (the register,
    [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md); revocation behind a
    Gateway, [CLT-modes-and-gateway](CLT-modes-and-gateway.md));
  - `a_marked_gateway_is_handed_the_revoked_certificates_with_their_renewals` (clause 34: an
    unmarked member is answered `403`, and an unchanged list `304`);
  - `a_bootstrap_certificate_is_not_handed_the_list` (clause 34);
  - `a_credential_revocation_is_answered_400` (clause 29): `{"credential": …}` is refused with
    `400`, and the list is unchanged.
-
  [`crates/fleet-agent/tests/gateway_revocation_e2e.rs`](../../crates/fleet-agent/tests/gateway_revocation_e2e.rs):
  `a_certificate_the_server_revokes_is_refused_behind_the_gateway` (clause 34; revocation behind a
  Gateway, [CLT-modes-and-gateway](CLT-modes-and-gateway.md)).
- The Server refuses to start on a bootstrap CA key that does not match `bootstrap_ca_file` or that
  is the client CA's key. Without `bootstrap_ca_key_file` it starts, admits a bootstrap certificate
  made elsewhere, and answers `POST /api/v1/bootstrap-certificates` with `409` (clause 17).
- A request carrying a bootstrap certificate the Server issued is listed with the
  `bootstrap_serial` that `GET /api/v1/bootstrap-certificates` lists for it.
  `PendingEnrolment` in the OpenAPI document carries the field (the pending list,
  [SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)).
- The tests that [SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md) names
  verify clauses 32 and 34 across instances.

Tests that carry `Verifies: SEC-admission-bootstrap-ca-optional` verify the CA keys on a token
(clauses 8, 17 and 35 to 41), against SoftHSM2 where a token is needed:

- A host certificate and a bootstrap certificate signed through a SoftHSM2 token verify against
  the CA certificate on the token, and each signature wrote an audit entry naming the key label
  (clauses 8, 17, 37, 38).
- A `pin_file` that others may read, or its group may write, fails startup naming it (clause 35).
- `[client_ca]` with both `key_file` and `key_label`, or a `key_label` without `[pkcs11]`, fails
  startup naming the keys. With either store, a `key_file` alone starts without a token (clauses
  8, 36).
- A module whose manufacturer is `SoftHSM` starts with the warning and the
  `pkcs11.software_token` audit entry (clause 39).
- The Server starts against a SoftHSM2 token whose `softhsm2.conf` is named only by
  `SOFTHSM2_CONF`, and `server.toml` holds no path of SoftHSM2's own beside `[pkcs11] module`
  (clause 39).
- `opamp-fleetctl pki token-init` creates the client CA's, the bootstrap CA's and the audit key on
  the token, none of them extractable. It signs both CA certificates through the token, writes no
  key file, and refuses a label the token already holds. `pki init --ca-keys-on-token` writes
  neither the client CA nor the bootstrap CA (the commands,
  [OPS-operator-program-fleetctl §7](OPS-operator-program-fleetctl.md),
  [OPS-operator-program-fleetctl §8](OPS-operator-program-fleetctl.md) and
  [OPS-operator-program-fleetctl §16](OPS-operator-program-fleetctl.md)).
- `client_ca_file` with two CA certificates admits a member of either. The Server accepts a renewal
  proof whose certificate the old CA signed, and the token's key signs the renewal (clause 40).
- Every certificate signed with a token key writes `pkcs11.signed` naming its label and use case,
  and with no place in the record nothing is signed (clause 38).
- On PostgreSQL, two instances name their CA keys by their labels on one SoftHSM2 token. They
  share one `cryptoki` context in one test process. Both start, and both sign renewals (clauses
  35, 41). [SEC-append-only-audit-record](SEC-append-only-audit-record.md) carries the check of the
  audit key's label across instances.

Further tests carry `Verifies: SEC-admission-bootstrap-ca-optional`:

- [`crates/fleet-agent/src/config/file.rs`](../../crates/fleet-agent/src/config/file.rs):
  `redaction_masks_credential_values_and_keeps_everything_else`.
-
  [`crates/fleet-agent/src/connection/settings.rs`](../../crates/fleet-agent/src/connection/settings.rs):
  `verify_sends_no_authorization_even_when_one_is_offered`.
- [`crates/fleet-agent/src/connection/csr.rs`](../../crates/fleet-agent/src/connection/csr.rs):
  `a_stale_staged_certificate_is_never_paired_with_another_key`,
  `a_swap_cut_short_recovers_to_a_matching_pair`,
  `accept_cut_short_at_any_step_recovers_to_a_matching_pair` and
  `the_state_directory_a_request_creates_is_owner_only`.
- [`crates/fleet-agent/src/engine.rs`](../../crates/fleet-agent/src/engine.rs):
  `a_new_certificate_request_is_owed_at_once_and_a_repeated_one_is_not`.
-
  [`crates/fleet-agent/src/gateway/revocations.rs`](../../crates/fleet-agent/src/gateway/revocations.rs):
  `an_oversized_revocation_list_is_refused_like_an_unreadable_one` and
  `the_revocation_list_is_fetched_without_authorization`.
- [`crates/fleet-agent/tests/enrolment_e2e.rs`](../../crates/fleet-agent/tests/enrolment_e2e.rs):
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_http`,
  `an_enrolment_and_a_renewal_each_issue_one_certificate_over_websocket` and
  `an_enrolment_needs_no_heartbeat`.
-
  [`crates/fleet-agent/tests/gateway_revocation_e2e.rs`](../../crates/fleet-agent/tests/gateway_revocation_e2e.rs):
  `an_unmarked_gateway_admits_nobody`.
- [`crates/fleet-agent/tests/gateway_tls.rs`](../../crates/fleet-agent/tests/gateway_tls.rs):
  `a_downstream_authorization_header_is_ignored_and_not_forwarded` and
  `a_downstream_websocket_authorization_header_is_ignored_and_not_forwarded`.
-
  [`crates/fleet-agent/tests/interop_opamp_go.rs`](../../crates/fleet-agent/tests/interop_opamp_go.rs):
  `opamp_go_client_against_our_tls_and_admission` and
  `our_client_against_opamp_go_server_requiring_a_client_certificate`.
- [`crates/fleet-agent/tests/service_smoke.rs`](../../crates/fleet-agent/tests/service_smoke.rs):
  `an_install_enrols_with_a_bootstrap_p12_and_the_service_runs_on_the_issued_certificate`.
- [`crates/fleet-core/src/pkcs11.rs`](../../crates/fleet-core/src/pkcs11.rs):
  `a_raw_signature_becomes_der` and `the_point_is_read_wrapped_or_bare`.
- [`crates/fleet-core/src/renewal.rs`](../../crates/fleet-core/src/renewal.rs):
  `a_length_past_the_content_does_not_parse` and
  `a_proof_round_trips_and_a_torn_one_does_not_parse`.
- [`crates/hivevm-pki/src/csr.rs`](../../crates/hivevm-pki/src/csr.rs):
  `a_request_is_exactly_one_pem_block`.
- [`crates/hivevm-pki/src/lib.rs`](../../crates/hivevm-pki/src/lib.rs):
  `a_serial_is_named_one_way`.
-
  [`crates/fleet-server/src/agent_plane/agent_cases.rs`](../../crates/fleet-server/src/agent_plane/agent_cases.rs):
  `the_gateways_list_body_keeps_its_bytes`.
- [`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
  `a_certificate_carries_the_key_fingerprint_of_its_request`,
  `a_proof_and_the_key_it_signs_come_from_one_pem_block`,
  `a_proof_from_another_ca_holds_only_for_a_client_leaf_it_issued` and
  `no_code_reads_a_request_through_another_pem_reader`.
- [`crates/fleet-server/src/config.rs`](../../crates/fleet-server/src/config.rs):
  `a_ca_key_is_a_file_or_a_label_and_a_label_needs_the_token` and
  `keys_on_the_token_do_not_make_an_instance_alone`.
-
  [`crates/fleet-server/src/operator_plane/credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs):
  `one_address_holds_one_password_hash_at_a_time`.
- [`crates/fleet-server/src/trust/enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
  `a_request_whose_bootstrap_certificate_is_revoked_is_withdrawn_unsigned` and
  `withdrawing_takes_only_the_waiting_requests_of_a_revoked_certificate`.
- [`crates/fleet-server/src/fleet/session.rs`](../../crates/fleet-server/src/fleet/session.rs):
  `a_report_refused_at_the_ceiling_binds_nothing`.
-
  [`crates/fleet-server/src/stores/postgres/enrolment.rs`](../../crates/fleet-server/src/stores/postgres/enrolment.rs):
  `an_approval_whose_bootstrap_certificate_the_list_names_signs_nothing`.
-
  [`crates/fleet-server/src/stores/postgres/ledger.rs`](../../crates/fleet-server/src/stores/postgres/ledger.rs):
  `an_approval_of_a_revoked_bootstrap_certificate_registers_nothing`,
  `one_list_version_never_names_two_gateway_bodies` and
  `the_prune_keeps_an_entry_a_valid_renewal_in_the_database_descends_from`.
-
  [`crates/fleet-server/src/trust/revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  `a_binding_being_written_counts_against_the_hosts_bound`,
  `a_check_does_not_rebuild_the_revoked_set`, `a_check_does_not_wait_for_a_host_write`,
  `a_check_does_not_wait_for_a_prune_to_write_the_hosts`,
  `a_failed_write_of_forgotten_hosts_fails_no_issuance_or_start`,
  `a_reload_keeps_each_chain_under_its_root`, `a_revocation_answers_the_same_through_every_change`
  and `an_approval_of_a_revoked_bootstrap_certificate_registers_nothing`.
- [`crates/fleet-server/src/listeners/tls.rs`](../../crates/fleet-server/src/listeners/tls.rs):
  `an_intermediate_named_like_the_client_ca_only_enrols`.
- [`crates/fleet-server/tests/instances.rs`](../../crates/fleet-server/tests/instances.rs):
  `a_duplicate_on_live_connections_of_different_peers_is_rekeyed`,
  `a_gateway_whose_instance_stopped_serves_the_list_and_the_floors_the_other_holds`,
  `a_revocation_committed_while_the_listening_connection_was_cut_ends_its_session_once_back`,
  `a_revocation_on_one_instance_ends_the_session_on_the_other`,
  `a_revocation_through_the_operator_plane_instance_ends_the_session_on_the_agent_plane_one`,
  `an_enrolment_approved_on_one_instance_is_handed_out_by_the_other`,
  `an_etag_one_instance_answered_is_answered_304_by_another`,
  `the_ceiling_on_agent_records_holds_across_instances` and
  `two_instances_on_one_token_both_sign_renewals`.
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  `a_certificate_whose_facts_do_not_read_is_refused_on_both_routes`,
  `a_kept_alive_connection_is_refused_once_its_certificate_expires`,
  `a_kept_alive_connection_reaches_the_download_no_further_once_its_certificate_expires`,
  `a_leaf_of_either_of_two_same_named_client_cas_is_admitted`,
  `a_renewal_request_is_read_from_exactly_one_pem_block`,
  `a_revocation_naming_no_certificate_is_answered_400`,
  `every_unavailable_reply_names_the_agent_it_answers` and
  `revoking_a_bootstrap_certificate_withdraws_the_requests_waiting_with_it`.
- [`crates/fleet-server/tests/pkcs11.rs`](../../crates/fleet-server/tests/pkcs11.rs):
  `a_bootstrap_key_on_the_token_is_its_own`,
  `a_host_moves_to_the_token_key_at_its_ordinary_renewal`, `a_label_two_tokens_carry_fails_startup`,
  `a_software_token_says_so`, `more_signers_than_sessions_take_turns_on_the_pool`,
  `the_server_starts_on_a_software_token_and_says_so`,
  `the_token_signs_and_every_signature_is_audited`, `what_is_not_there_fails_startup_naming_it` and
  `without_a_record_nothing_is_signed`.
- [`crates/fleet-server/tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs):
  `a_cross_site_enrolment_decision_is_refused` and
  `a_post_from_a_foreign_origin_without_fetch_metadata_is_refused`.
- [`crates/fleet-tools/src/pki.rs`](../../crates/fleet-tools/src/pki.rs):
  `init_with_the_ca_keys_on_the_token_leaves_both_cas_to_it` and
  `token_init_makes_the_keys_on_the_token_and_writes_none`.
- [`crates/fleet-tools/tests/token_init_e2e.rs`](../../crates/fleet-tools/tests/token_init_e2e.rs):
  `the_server_signs_with_what_token_init_made`.

These tests also carry `Verifies: Q-2`. Each holds a bound on state a peer can grow:

- [`credentials.rs`](../../crates/fleet-server/src/operator_plane/credentials.rs):
  `a_basic_verification_is_remembered_and_bounded`,
  `one_address_holds_one_password_hash_at_a_time` and
  `password_hashes_are_bounded_and_off_the_async_workers` (clause 2);
- [`throttle.rs`](../../crates/fleet-server/src/trust/throttle.rs):
  `the_table_is_bounded_and_drops_the_oldest` (clause 19);
- [`enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs): `the_queue_is_bounded`;
- [`revocation.rs`](../../crates/fleet-server/src/trust/revocation.rs):
  `a_binding_being_written_counts_against_the_hosts_bound`,
  `a_host_is_bounded_and_speaks_only_for_its_own_agents` and
  `the_list_and_the_register_are_bounded`.

**Not mechanically decidable:** clauses 12 and 20. Review holds them.

- Clause 12 decides what is *not* built beyond the host. No test can show the absence of a
  per-Agent authorization the design rejects.
- Clause 20 rests on the CAs a Gateway trusts, which the Server cannot see.
