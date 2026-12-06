# Spec: ML-DSA-65 certificates on the Agent plane, and the retirement of the classical client CA

## Problem

Every certificate on the Agent plane is ECDSA P-256: the server CA and the Server's and
Gateways' certificates, the client CA and every host certificate. A large quantum computer
recovers an ECDSA key from its public half. Whoever holds one can then mint a member certificate
through the client CA, and admission is membership alone. They can also stand in for the Server
through the server CA. The key exchange and the package signatures already resist such a
computer. The authentication of the link does not, and the operator has no way to change that.

## Solution

An operator adds an ML-DSA server CA and an ML-DSA client CA to the fleet, beside the classical
ones, and gives the Server and each Gateway an ML-DSA certificate. They then give each host the
ML-DSA server CA in its `server-ca.pem`. From then on that host's Client accepts only the ML-DSA
chain from its Server and its Gateway; its own telemetry and third-party package mirrors keep the
classical chain. At its next ordinary renewal it asks for an ML-DSA-65 certificate, so both ends
of its connection are authenticated with ML-DSA. A Host moves at once only once, and only from a
chain the Server signed back to an enrolment an operator approved; any other move waits for an
operator. Foreign agents and
hosts without the new anchor keep the classical chain. When `server pki status` shows that no
Host the operator cares for still holds a classical certificate, the operator retires the
classical client CA with one `opamp-fleetctl pki` command and a restart. The decision and its
reasons are [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md).

## Existing behaviour

- **What changes:** in every build, the classical renewal of a certificate the register holds under
  another key, which is refused; the TLS provider of a build with `post-quantum`, which verifies and
  signs ML-DSA; the Agent plane's and a Gateway's listener, which hold a second chain and choose per
  handshake; the Client's trust, which names its ML-DSA anchors and then accepts nothing else from
  its Server; the key a Client makes for a request; the Server's signing, which picks the CA by the
  request's key kind and sends a move from a chain not rooted in an approved enrolment, or a further
  move of a Host, to the pending queue; the listing of that queue and the Enrolments tab, which gain
  a `kind` and the renewed certificate; the configuration keys `_ml_dsa` in `[tls]`, `[client_ca]`
  and `[gateway.tls]`; `server pki status` and the Server's watch, which read every CA of a bundle;
  the `pki` commands of `opamp-fleetctl`; the fleet's files.
- **What must stay:** everything a default build does but three changes to the classical renewal: a
  twin's renewal is refused, a registered certificate's Host and subject values come from the
  register, and a certificate outside the register renews under the Host derived from its issuer and
  serial, never its SAN's. Also everything a build with the feature does for a peer without an
  ML-DSA anchor. A foreign agent, the Go interop agent, a Client whose `server-ca.pem` holds the
  classical CA alone, the Operator plane and enrolment with a bootstrap certificate all see the
  classical chain as today. A host with the anchor still enrols with its classical bootstrap
  certificate, over the ML-DSA server chain. A Client's own telemetry and a download from a
  third-party mirror accept the classical chain as today. The tests that pin this are the TLS tests
  of `opamp`, the Server's mutual-TLS, enrolment and renewal tests, the Client's CSR and renewal
  tests, the Gateway's TLS, enrolment and revocation tests, the `pki` tests of both programs, and
  the Go interop test. They must pass in both builds, unchanged but for the fields the pending
  queue's listing gains.
- **Migration:** the register keeps its shape; it already names each certificate's issuer,
  which tells the kinds apart. The pending queue's entries gain their `kind`, the renewed
  certificate and its end, in `data_dir/enrolment.json` and in the PostgreSQL table. An entry
  without them reads as an enrolment. The table's migration names the release before as the
  oldest Server that understands it. A fleet moves in this order, and the manual says so:
  1. the operator adds the ML-DSA set with `pki add-ml-dsa`;
  2. the Server takes its ML-DSA pair and the ML-DSA client CA, and restarts;
  3. each Gateway takes its ML-DSA pair and the ML-DSA client CA, and restarts. Third-party
     mirrors and telemetry collectors need nothing;
  4. each host takes the new `server-ca.pem`, by an edit of its copy or a reinstall, restarts,
     and moves at its next renewal;
  5. the operator retires the classical client CA, once `server pki status` says it may.
  A host given the anchor before its hop serves the ML-DSA chain cannot connect until the hop
  does. Taking the anchor out of its file reverses that.
- **Rolling update and rollback:** a Server release before this one refuses the `_ml_dsa` keys
  as unknown. Rolling back the Server means removing them first. Every host that holds the
  ML-DSA anchor is then cut off at once, because it accepts no classical chain. Every host that
  holds an ML-DSA certificate stays cut off until it enrols again. A Client downgraded to a build
  that cannot load its ML-DSA pair refuses to start, so its self-update's probation rolls it
  back. The manual says all of this.

## Goals served

- Q-1 — the link between this project's ends cannot be impersonated by a quantum computer once
  the classical client CA is retired.
- G-17 — every connection still authenticates both ends, now with ML-DSA where both can.

## User stories

1. As an operator, I want to add ML-DSA CAs to my existing fleet with the tool I already use, so
   that I need not rebuild the fleet.
2. As an operator, I want to make a new fleet with ML-DSA from the start, so that no host ever
   holds a classical host certificate.
3. As an operator, I want the Server and each Gateway to serve both chains, so that foreign agents
   keep working while my hosts move.
4. As an operator, I want a host to move by getting the new `server-ca.pem`, so that I touch one
   file per host and nothing else.
5. As an operator, I want a host that cannot reach the ML-DSA chain to keep its old certificate,
   so that a failed move does not strand it.
6. As an operator, I want a host with the ML-DSA anchor to refuse a classical server chain, so
   that a forged classical server certificate cannot fool it.
7. As an operator, I want to see which Hosts and Agents still hold a classical certificate, so that
   I know when I may retire the classical client CA.
8. As an operator, I want one command that writes the trust without the classical client CA, so
   that retiring it is a file and a restart.
9. As an operator, I want to revoke an ML-DSA certificate as I revoke a classical one, on the
   Server and behind a Gateway.
10. As an operator who builds without `post-quantum`, I want nothing to change, so that my
    build carries no ML-DSA code.
11. As an operator, I want a Host whose chain does not go back to an enrolment I approved, and
    every further move of a Host, to wait for my approval, so that a certificate minted or a key
    recovered by a quantum adversary cannot move to ML-DSA unseen.

## Implementation decisions

- The ML-DSA-65 verifier, the ML-DSA-65 key loading and signing, the
  listener's choice of chain, and the Client's naming of its anchors and its refusal of a
  classical chain live in `opamp`'s TLS module, behind its `post-quantum` feature. Every rustls
  configuration and every reqwest client built from the process provider so gains them. Every
  strict `https://` connection takes a rustls configuration `opamp` builds, so the naming and the
  refusal hold there too. `opamp` also offers the exempt form, which accepts the classical chain
  from the same trust, for the Client's own telemetry and third-party mirrors.
- `fleet-core` holds one key type for a host or CA key, classical or ML-DSA-65, with its PEM,
  public key, signature and fingerprint. It reads ML-DSA requests and certificates and builds
  ML-DSA certificates with `x509-cert`. The check that a CA issued a certificate, and the check of
  a renewal or bootstrap proof, verify ML-DSA through it. `rcgen` keeps the classical paths.
- The Server's signer port keeps its shape. Behind it the local CA holds one or two keys and
  routes a request by its key kind. A PKCS#11 key stays classical.
- The Client decides the key kind of a new request by the trust it loaded for the connection
  the request travels on, the same trust the chain rule reads. Nothing else changes in its
  renewal, its proof, or its verification by connecting.
- The Server signs a move at once only as a Host's first move, from a certificate its register
  holds, matched by issuer, serial and the SHA-256 of its public key, whose chain of predecessors
  goes back to an enrolment an operator approved. Any other move joins the pending queue under
  its Host, outside the enrolment window too. A Host holds one entry, a newer move replacing the
  older. The entry expires when the renewed certificate ends, is revoked or no longer chains to
  `client_ca_file`, and an approval checks that again. The existing approval routes decide it; a
  rejection closes no connection, and a replaced entry answers `404`. The listing and the
  Enrolments tab show its `kind` and the renewed certificate in fields of their own, and the
  audit names the `kind`. An ML-DSA renewal of an ML-DSA certificate the register does not hold
  is answered `BadRequest`. A move from a chain not rooted in an approved enrolment is filed
  under the Host derived from its root, never under the Host a certificate names, so it neither
  blocks nor replaces a registered Host's move. Ticket 04 refuses every move it does not sign at
  once, and ticket 05 brings the queue.
- In every build, a renewal of either kind whose renewed certificate's issuer and serial the
  register holds under another key fingerprint is refused, and a registered certificate's Host
  and subject values come from the register. A renewal of a certificate the register does not
  hold takes the Host derived from its issuer and serial, never its SAN's; an offline-provisioned
  certificate naming a Host so lands under a new Host after its first renewal. These change
  today's classical renewal, need no feature, and landed with this plan; the tickets keep them.
- The strict chain rule covers OpAMP with every candidate endpoint, downloads and floors from the
  Server's origin, and a Gateway's fetches from the Server. The Client's own telemetry and
  third-party mirrors are exempt.
- The verifiers take ML-DSA-65 alone; ML-DSA-44 and ML-DSA-87 are refused everywhere.
- `server pki status` opens the configured store read-only, as the migration commands open it,
  and reads the register of signed certificates and the Hosts. Hosts still on a classical
  certificate do not change its exit code; a store it cannot read makes it warn and exit `1`.
- The new `pki` commands follow the rules of the existing ones: nothing overwritten, nothing half
  written, keys `0600`. An ML-DSA file is named as its classical twin with `-ml-dsa`; the bundles
  are `server-cas.pem` and `client-cas.pem`. With the classical CAs on a token, `token-init
  --ml-dsa` makes the ML-DSA client CA as files and writes the client bundle.
- The ML-DSA PKCS#8 form is the `seed` form `ml-dsa` writes.

## Testing decisions

- The handshake is tested in `opamp` with certificates built by `x509-cert` in the tests. It
  copies the listener tests of the key exchange group.
- The Server is tested through its mutual-TLS and renewal tests, the Client through the renewal
  e2e against a real Server, and the Gateway through its e2e and revocation tests. Each runs in
  the build with the feature; the default build runs the existing suite unchanged.
- The Go interop test checks that the Go agent still gets the classical chain.
- Every new reader of untrusted bytes gets a fuzz target: the verifier's public key and
  signature (with the tracer bullet), an ML-DSA request, an ML-DSA certificate and its issuer
  check, and a renewal proof with an ML-DSA signature (with `fleet-core`).

## Out of scope

- the move of a running fleet to ML-DSA certificates: the pending queue of moves, a Client that
  moves at its renewal, a Gateway on both legs, and the retirement of the classical client CA.
  The human narrowed this plan to its building blocks on 2026-12-06; the tickets cut for the move
  wait in the backlog entry `docs/backlog/fleet-move-to-ml-dsa-deferred.md`. Until they are
  worked, a move the Server does not sign at once is answered `BadRequest`;
- composite certificates, and ML-DSA on the Operator plane;
- ML-DSA bootstrap certificates, and ML-DSA keys on a token;
- retiring the classical server CA;
- a Server-side pin that refuses a classical certificate to a Host that held an ML-DSA one;
- delivering a trust anchor through the Server;
- rotating the ML-DSA client CA, and post-quantum authentication of the Operator plane, which
  stay follow-ups of the record.

## ADR impact

- New, proposed: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md).
  It must be accepted before ticket 01 starts. It narrows the records below rather than
  superseding them, and the next normalization consolidates them.
- Narrowed by it, binding the rest unchanged:
  [SEC-tls13-bounded-input-capped-waits](../../adr/SEC-tls13-bounded-input-capped-waits.md),
  [DEV-six-crates-tokio-axum-socket2](../../adr/DEV-six-crates-tokio-axum-socket2.md),
  [SEC-admission-by-client-certificate](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-bootstrap-certificates-and-enrolment](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [OPS-operator-program-fleetctl](../../adr/OPS-operator-program-fleetctl.md),
  [CLT-modes-and-gateway](../../adr/CLT-modes-and-gateway.md) and
  [PKG-signatures-hybrid-ml-dsa](../../adr/PKG-signatures-hybrid-ml-dsa.md).
- Bound and unchanged:
  [SEC-key-exchange-hybrid-ml-kem](../../adr/SEC-key-exchange-hybrid-ml-kem.md),
  [SEC-suites-prefer-256-bit-keys](../../adr/SEC-suites-prefer-256-bit-keys.md),
  [SEC-secrets-wiped-client-copies-locked](../../adr/SEC-secrets-wiped-client-copies-locked.md),
  [SEC-connection-settings-never-plaintext](../../adr/SEC-connection-settings-never-plaintext.md),
  [CLT-certificate-expiry-measured](../../adr/CLT-certificate-expiry-measured.md),
  [SRV-state-stores-contract-pair](../../adr/SRV-state-stores-contract-pair.md),
  [SEC-append-only-audit-record](../../adr/SEC-append-only-audit-record.md),
  [DEV-ports-and-adapters](../../adr/DEV-ports-and-adapters.md), and the `NUC-` ADRs the sensor
  lists for each ticket's paths.
