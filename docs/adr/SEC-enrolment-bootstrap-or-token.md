# SEC-enrolment-bootstrap-or-token: Enrolment by bootstrap certificate or token, approved by an operator, for at most 90 days

- **Status:** 🟢 accepted
- **Date:** 2026-12-10
- **Deciders:** Markus Brigl
- **Applies to:** the bootstrap-certificate, enrolment and `/api/v1/enrolment-tokens` routes of the Operator plane in `crates/fleet-server/src/operator_plane/api/enrolment.rs` and `crates/fleet-server/src/operator_plane/operator_cases.rs`, the issuing and recording of bootstrap certificates in `crates/fleet-server/src/trust/bootstrap.rs`, the signing of host certificates and the life a classical or an ML-DSA-65 client certificate takes in `crates/fleet-server/src/trust/ca.rs`, the approval and renewal paths in `crates/fleet-server/src/fleet/approval.rs`, the pending queue, its requesters and the rejected keys in `crates/fleet-server/src/trust/enrolment.rs`, the enrolment tokens in `crates/fleet-server/src/trust/enrolment_token.rs`, the filesystem and PostgreSQL adapters of the queue and the tokens under `crates/fleet-server/src/stores/fs/` and `crates/fleet-server-ha/src/stores/postgres/` and their tables in the schema, the enrolment listener and its admission in `crates/fleet-server/src/agent_plane/transport.rs` and the queue's answer in `crates/fleet-server/src/agent_plane/agent_cases.rs`, the `[enrolment]` section and `[client_ca] validity_days` of `server.toml` and their checks in `crates/fleet-server/src/trust/sections.rs`, `config/server.toml`, the password rule in `crates/fleet-protocol/src/pkcs12.rs`, the opening of a `bootstrap.p12` in `crates/fleet-protocol/src/identity/pkcs12.rs` and the reading of a password file in `crates/hivevm-nofollow/src/password.rs`, the Enrolments tab in `crates/fleet-server/static/index.html`, the `[enrolment]` section of `supervisor.toml` and its parsing in `crates/fleet-agent/src/config/mod.rs`, `service install`, its flags and the questionnaire in `crates/fleet-agent/src/cli.rs`, `crates/fleet-agent/src/main.rs` and `crates/fleet-agent/src/config/init.rs`, the enrolment in `crates/fleet-agent/src/service/enrol.rs`, the steps `packaging/linux/postinst` prints, the `p12-keystore` crate in `Cargo.toml`, and every document that tells an operator how to issue, hand out, revoke, list or delete a bootstrap certificate or an enrolment token, approve an enrolment, install a Client or enrol a host, or that names the life of a client certificate or the upgrade step that lowers it

## Context

A host becomes a Host by enrolment. It asks with a bootstrap certificate or with an enrolment
token, files a CSR, and waits until an operator approves it. Admission itself is by the client
certificate the Server issues then
([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). This ADR governs
both ways in, from the bootstrap certificate's or the token's issue to the host certificate it
leads to, the life of that certificate, and the install that carries the credential onto a host.

The specification forbids the Server to hand a host the private key of its client certificate.
That key is made on the host. The bootstrap key is the one key the Server makes, good only to ask
for enrolment ([specification](../SPECIFICATION.md), *Threats & Forbidden Actions*). How that key
leaves the Server is part of this decision. With a token the Server makes no key at all.

The forces of the bootstrap certificate:

- **The bootstrap key must not travel in the clear.** Between the UI and the host a plaintext key
  is a file in a download folder, a ticket or a mail. Whoever holds it can join the enrolment queue
  under that bootstrap certificate's subject, which is what the approver judges by.
- **A key the page drops is gone.** An operator who closes the tab, or who hands the same bootstrap
  certificate to a second host a day later, would have to issue a new one. The record would grow by
  one certificate per mishap, each valid for days.
- **PKCS#12 is the format operators' tools know** for "a certificate with its key, under a
  password". OpenSSL, Windows, macOS Keychain and Java import it. OpenSSL 3 writes it by default
  with AES-256-CBC under PBKDF2 and an HMAC-SHA-256 MAC. `rustls` and `rcgen` read PEM and DER
  only, and OpenSSL is banned from the build (`deny.toml`,
  [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md)).
- **The password protects one thing:** the bootstrap key inside `bootstrap.p12`. That key does not
  admit a host. It lets a host file an enrolment request while a window is open, and every request
  waits for an operator. A leaked file is attacked offline, where no rate limit applies. The
  requests it yields take places in the queue and may arrive through Gateways. The operator types
  the password twice, once at issue and once on the host, often for one host at a time.
- **One bootstrap certificate is handed to many hosts,** per customer and site. Whoever holds one
  could fill the whole queue with requests for fresh keys, so that every other host is refused
  until the window closes. A bound per certificate must still let a whole site enrol at once.
- **A Host is described by its subject values:** country, state, locality, organization,
  organizational unit, organization identifier. They are carried over from the bootstrap
  certificate or the token it enrolled with and enter the effective description as `fleet.host.*`.
  A Selector can then target a customer or a site by values the Server issued and no Agent can
  forge. The certificate carries what is stable and assigns responsibility; anything that changes
  belongs elsewhere.
- **A bootstrap certificate may come from a foreign PKI** when the Server holds no
  `bootstrap_ca_key_file`. The Server cannot assume that what it reads from one is well-formed. The
  host itself chooses the CSR's subject, which is never trusted.
- **A revoked row stays until its certificate ends,** up to 90 days, and counts toward the
  record's 10 000 entries. The revocation keeps a certificate out; the record is what the operator
  reads.
- **A packaged install never lies beside the fleet's files.** The `.deb` and the `.rpm` deliver the
  program under `/usr/libexec/<PRODUCT_NAME>/`, and `std::env::current_exe` resolves symbolic links
  on Linux. Its post-install must not enrol: the enrolment waits for an operator, and `apt` or
  `dnf` would hold the package database while it waits. The `.msi` takes the fleet's files and
  leaves the enrolment to the service, which
  [CLT-install-uninstall-scripts](CLT-install-uninstall-scripts.md) decides.
- **A request's id is its key's fingerprint, and the Client re-sends it until it is answered.** A
  rejection the queue forgets when its window closes lets the same key wait again in the next
  window. A database restored from before an approval no longer knows it, and the host sends the
  same request again. The operator must be able to refuse that key for good, before the window
  opens.
- **A scripted install has no terminal.** A password must reach it without being typed, without
  the process list, and without the environment, which a child process inherits.
- **The Server's own UI is rudimentary.** The specification ships no production UI (Non-Goal
  *Shipping a production UI*); the Server's page serves basic operation. Any UI drives the fleet
  through the REST API alone (G-5), so the Enrolments tab uses no route the API does not offer.

The forces of the enrolment token:

- **Automation finds the bootstrap certificate awkward.** A provisioning tool such as cloud-init,
  an MDM or Ansible has to deliver a PKCS#12 file and its password to each host. A string in one
  file is what such tools pass most easily. Other systems enrol by such a string: Kubernetes'
  kubelet TLS bootstrap, Elastic Fleet's enrolment tokens, SPIRE's join tokens.
- **A listener has one client-certificate rule.**
  [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) considered *a
  bootstrap token in a header instead of a bootstrap certificate* and rejected it: a token in HTTP
  would make the Agent plane's certificate optional, or need a third listener. The human chose the
  third listener, so the Agent plane keeps `ClientAuth::Required` without an exception. The
  specification's *Threats* section names the enrolment listener as the one place a peer reaches
  the Server without a client certificate, and only to send a certificate request.
- **The approval stays.** The human requires that an operator approves every host. A token is
  permission to ask, never admission. An intercepted token therefore files a request the operator
  sees with its key's fingerprint, and enrols nothing unseen.
- **A token is a secret that travels.** It crosses the network on every enrolment request and can
  reach a proxy or a log on the way. So it opens as little as possible, ends early, and is stored on
  the Server only as a hash.
- **The key stays on the host.** The Client makes the key and sends a CSR, as with a bootstrap
  certificate.
- **Q-2 bounds every input and queue.** A listener open to peers without a certificate is the
  first place an unauthenticated peer reaches. It reads the token before anything else, and the
  admission throttle counts every refused token.
- **One token serves a rollout.** The human chose a token for several hosts, with an end and a
  bounded number of hosts, as a bootstrap certificate serves several hosts.
- **Both ways stay.** The human keeps the bootstrap certificate beside the token.
- **A Gateway comes later.** The human leaves enrolment by token through a Gateway out. A Gateway
  admits no peer without a certificate.

The forces of the client certificate's life:

- **Q-7** of the [specification](../SPECIFICATION.md) asks that every client certificate the
  Server issues end at most 90 days after it is issued. **Q-1**'s refusals set the pattern: a
  setting that breaks a quality goal stops the start, naming the setting.
- [SEC-admission-bootstrap-ca-optional §8](SEC-admission-bootstrap-ca-optional.md) has the Server
  sign CSRs as a local CA while `[client_ca]` is configured. It sets `validity_days` to 30 by
  default and refuses `0`, and bounds nothing above.
  [SEC-post-quantum-hybrid §35](SEC-post-quantum-hybrid.md) lets the ML-DSA client CA
  take the same `validity_days`, so an ML-DSA-65 client certificate needs the same bound.
- **The bound adds to the record and contradicts none of it.** The default of 30 stays, and so
  does the refusal of `0`. Only the values above 90 are refused.
- **A bootstrap certificate is bounded already.** `MAX_VALIDITY_DAYS = 90` in
  `crates/fleet-server/src/trust/bootstrap.rs` caps the life an operator may ask for
  ([OPS-operator-program-fleetctl §14](OPS-operator-program-fleetctl.md)). That cap answers a
  request on the Operator plane with `400`. The bound on the client certificate is on a file read
  at startup. The two numbers agree, but each follows its own reason.
- **A host has ten days to renew.** The Client renews at two thirds of the life (`RENEW_AFTER`
  in `crates/fleet-agent/src/connection/csr.rs`,
  [SEC-admission-bootstrap-ca-optional §10](SEC-admission-bootstrap-ca-optional.md)). A host
  that leaves just before that point has a third of 30 days, ten days, before its certificate
  ends, as [SEC-admission-bootstrap-ca-optional §8](SEC-admission-bootstrap-ca-optional.md)
  states.
- **The refusal breaks a configuration with a longer life.** An operator who chose a longer life
  must lower it before the upgrade, or the Server does not start.

This serves **G-17** (the connection is secured and the Agent is identified), **G-11** (the Client
runs as an OS service, installed by script), **G-15** (a host only a Gateway reaches enrols
through it), **G-5** (any UI drives the fleet through the REST API alone), **Q-1** (no credential
travels unencrypted beyond the loopback), **Q-2** (untrusted input is bounded and fuzzed), **Q-3**
(a new dependency passes the supply-chain gate) and **Q-7** (a client certificate ends on its
own). The subject values describe and select; they authorize nothing, and the specification's
Non-Goal *Authorization and multi-tenancy* stands.

## Decision

We will let a host ask for enrolment with a bootstrap certificate or an enrolment token, and sign
its CSR only on an operator's approval into a client certificate of at most 90 days.

1. **The operator names six subject attributes, organization and organizational unit required and
   the others optional, and the Server the rest.** `subject` takes:
   - `country` (C): exactly two upper-case letters, ISO 3166-1 alpha-2, encoded as
     `PrintableString`;
   - `state` (ST), `locality` (L), `organization` (O), `organizational_unit` (OU) and
     `organization_identifier` (2.5.4.97): each 1 to 64 characters of UTF-8 without control
     characters, encoded as `UTF8String`, in no format of the Server's choosing. A UUID is one such
     value.

   The rules on these attributes:
   - `organization` and `organizational_unit` are required. The Server answers a request without
     either `400`, naming it. Every Host therefore has a customer and a site its Selectors can rely
     on.
   - The other four are optional.
   - Each attribute may appear at most once.
   - The Server answers a key outside this set `400`.
   - The Server sets the common name by the rule of the fleet's certificate names
     ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)). The operator never sets
     it.
   - The order in the subject is C, ST, L, O, OU, organizationIdentifier, CN.
   - The values describe and select through the effective description. They authorize nothing.

2. **A bootstrap certificate's subject is the operator's choice per issue, and the host certificate
   carries it.**
   - The common name of a bootstrap certificate follows the rule of the fleet's certificate names
     ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).
   - Its other attributes are what the issuing request names (clause 1), not the bootstrap CA's.
     The organization behind the CA is read from its issuer.
   - A host certificate carries the bootstrap certificate's values (clause 18, and the approval's
     copy of them in [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)). It carries
     its own common name under that rule.

3. **The Server issues a bootstrap certificate on request, always as a PKCS#12 file.**
   - The request is `POST /api/v1/bootstrap-certificates` with a JSON body
     `{"subject": {…}, "validity_days": n, "password": "…"}` and `Content-Type: application/json`,
     as for `POST /api/v1/revocations`.
     [OPS-operator-program-fleetctl §14](OPS-operator-program-fleetctl.md) bounds
     `validity_days`.
   - `password` is required. The Server answers a request without it `400`, naming it.
   - The Server makes a fresh ECDSA P-256 key and signs a certificate with the bootstrap CA's key.
     The certificate is `CA:FALSE`, `digitalSignature`, `clientAuth`, with a 16-byte random serial
     ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)) and no subject
     alternative name.
   - This key is the one key the specification lets the Server make, good only to ask for
     enrolment ([specification](../SPECIFICATION.md), *Threats & Forbidden Actions*).
   - The Server makes the PKCS#12 file of clause 4. It records and keeps the file as the record of
     issued bootstrap certificates states
     ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)).
   - The Server answers `201` with `serial`, `subject`, `not_before`, `not_after` and
     `certificate_pem`, and no `private_key_pem`.
   - The key exists in plaintext only in the Server's memory while it issues. It leaves the Server
     only inside that file.
   - A host that needs the pair as PEM takes it out of the file with
     `opamp-fleetctl pki p12-extract`
     ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).

4. **The file.**
   - A `bootstrap.p12` holds one private key and the one bootstrap certificate it belongs to, and
     nothing else: neither the bootstrap CA, nor the server CA, nor any other certificate.
   - Key and certificate are encrypted with PBES2: PBKDF2-HMAC-SHA-256 at 600 000 iterations and
     AES-256-CBC.
   - The file carries an HMAC-SHA-256 MAC at 600 000 iterations.
   - The Server writes the file and the Client reads it with `p12-keystore` (clause 24).

5. **A password is 8 to 128 characters of UTF-8 without control characters.**
   - The Server answers anything else `400`.
   - The rule applies where a password is chosen, when a bootstrap certificate is issued. A file
     issued before opens with the password it was issued under.
   - Nothing stores, logs or audits the password, on the Server or on the host.
   - The password reaches the Server on the Operator plane, which beyond the loopback serves TLS
     only ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).

6. **The server CA stays a file of its own.**
   - `server-ca.pem` is the trust anchor. It is written as `[tls] ca_file` and kept for every later
     connection and renewal, while the bootstrap identity serves once and is removed
     ([CLT-installed-service-and-layout](CLT-installed-service-and-layout.md)).
   - It may hold the classical and the ML-DSA server CA
     ([SEC-post-quantum-hybrid §33](SEC-post-quantum-hybrid.md)).
   - It comes from the operator's offline directory, not from the Server it is meant to verify.
   - The Server never puts it into a PKCS#12 file.

7. **Only a revoked entry is deleted, and its revocation stays.**
   - `DELETE /api/v1/bootstrap-certificates/{serial}` removes the entry and any PKCS#12 file of a
     certificate whose revocation is on the list, and answers `204`.
   - It answers `409` for a certificate that is not revoked; the operator revokes it first. It
     answers `404` for a serial the record does not hold.
   - It does not touch the revocation list. The certificate stays refused at the handshake for as
     long as it is valid
     ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
   - A request that still carries the certificate is shown as *not issued here*, as one with a
     certificate made elsewhere is.
   - The operator may still lift the revocation of a deleted certificate through
     `DELETE /api/v1/revocations/{id}`, which lets it enrol again. The record does not list it
     again.
   - The route is cross-site protected, as every changing route of the plane is
     ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).

8. **The Enrolments tab issues, lists, revokes and deletes bootstrap certificates.**
   - The tab issues one through the route of clause 3, with the six fields of clause 1, the
     validity and the password the operator types. Organization, organizational unit and the
     password are required. The operator chooses the country from a list of ISO 3166-1 codes.
   - The operator types the password twice, and the tab sends nothing while the two differ.
   - The page never holds a private key: the Server keeps every certificate the page issues as a
     PKCS#12 file.
   - The row of each certificate whose entry says `p12` offers **Save bootstrap.p12**, in any page
     and at any time. It saves through the download route of the record of issued bootstrap
     certificates ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)). A
     certificate issued elsewhere offers nothing to save.
   - The tab lists the certificates of `GET /api/v1/bootstrap-certificates`, each with its subject
     values. A valid one has a press that revokes it by its serial with the authority `bootstrap`.
     A revoked one has a **Delete** press that asks first and then deletes its entry through the
     route of clause 7.
   - Each pending request shows the subject values, serial and end of the entry its
     `bootstrap_serial` names (clause 16). It says so when no entry matches.
   - The tab uses no route the REST API does not offer.

9. **The enrolment listener.**
   - `[enrolment] token_listen` in `server.toml` names its address. Without the key the Server
     opens no enrolment listener and accepts no token.
   - The key needs `[enrolment]` and `[client_ca]`. An address equal to the Agent plane's or the
     Operator plane's fails startup, naming the key.
   - An `[enrolment]` with `token_listen` needs no `bootstrap_ca_file`
     ([SEC-admission-bootstrap-ca-optional §17](SEC-admission-bootstrap-ca-optional.md)).
   - An instance opens the listener exactly when it opens the Agent plane
     ([SRV-instances-share-one-database](SRV-instances-share-one-database.md)). It opens no plane
     of its own.
   - The listener serves TLS 1.3 with the Agent plane's server certificate and key (`[tls]`). Its
     handshake asks for no client certificate.
   - It serves `/v1/opamp` over WebSocket and plain HTTP, and nothing else. Every other path answers
     `404`.

10. **An enrolment token.**
    - A token is `ofe1.<id>.<secret>`. `<id>` is 12 random bytes and `<secret>` 32 random bytes,
      each base64url without padding.
    - For each token the Server keeps:
      - the id and the SHA-256 of the secret;
      - the subject values, the end, and when it was issued;
      - `max_hosts` and the keys it has filed.
    - The Server never keeps the secret.
    - The Server shows the token once, in the answer to its issue. Nothing logs or audits the
      secret, on the Server or on the host.
    - The Server compares the secret's hash in constant time.

11. **The Operator plane issues, lists and deletes tokens.**
    - `POST /api/v1/enrolment-tokens` takes `{"subject": {…}, "validity_days": n, "max_hosts": m}`.
    - `subject` follows the six attributes of clause 1. The Server refuses the request `400` as that
      clause does.
    - `validity_days` is 1 to 90 and defaults to 10. `max_hosts` is 1 to 1024 and defaults to 1. The
      Server answers any other value `400`, naming the field.
    - The Server answers `201` with `id`, `token`, `subject`, `not_after_ms` and `max_hosts`.
    - `GET /api/v1/enrolment-tokens` lists every token with its id, subject, end, `max_hosts` and
      the number of keys it has filed. It never lists a secret.
    - `DELETE /api/v1/enrolment-tokens/{id}` deletes a token at once. Requests it has filed stay in
      the queue for the operator to decide.
    - The Server audits `enrolment.token_issued` and `enrolment.token_deleted` with the token's id.
    - The routes are cross-site protected, as every changing route of the plane is.

12. **The listener admits a token, and nothing else.**
    - A request carries the token as `Authorization: Bearer <token>`: the WebSocket upgrade, or each
      plain-HTTP POST.
    - The Server admits the request only while an enrolment window is open.
    - It admits only a token that exists, matches, has not ended, and has filed fewer keys than
      `max_hosts`.
    - It admits a re-sent CSR whose key the token has filed while the token has not ended.
    - Outside a window the Server answers `503`, as on the Agent plane. Every other refusal is `401`
      and does not say which check failed.
    - Each refusal counts as a failure in the admission throttle of the peer's address
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
    - The Server reads the header before it reads a body. A header longer than 256 bytes is refused
      unread.

13. **The token records live with the other enrolment records.**
    - With the filesystem store the Server keeps them in `data_dir/enrolment-tokens.json`, readable
      by the Server's account alone.
    - With PostgreSQL it keeps them in a table of their own, so every instance admits the same
      tokens ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)).
    - Counting a filed key and checking `max_hosts` is one atomic step on either store.

14. **An enrolment connection may only send a CSR, the CSR waits for an operator, and one bootstrap
    certificate holds at most a share of the queue.**
    - The Server admits an enrolment connection only while the window is open.
    - Outside a window it answers `503`. The throttle of failed handshakes per address
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)) does not count
      that answer, so hosts waiting for an operator cannot throttle the members behind the same
      address.
    - The Server reads nothing from its messages but
      `connection_settings_request.opamp.certificate_request`. It creates no Agent record, assigns
      nothing, and makes no offer but the issued certificate.
    - The Server answers a message without a CSR with its capabilities and nothing else, so the
      Client learns that it may send one.
    - The CSR enters a pending queue keyed by its public key, so a re-sent CSR joins its own entry.
      The Client keeps its pending key and re-sends the same CSR until it is answered.
    - Once the deferred move of the fleet to ML-DSA is under way, the queue also holds the moves
      that wait for an operator
      ([SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md)). A member sends a
      move on its own connection, with the window open or closed.
    - The queue holds at most 1024 requests, enrolments and moves together.
    - The requests of one bootstrap certificate, by its issuer and serial, hold at most
      `[enrolment] max_pending_per_bootstrap` of them, 256 by default. The value runs from 1 to
      1024. Anything else fails startup, naming the key.
    - The Server answers a CSR beyond either bound with `ServerErrorResponse` `Unavailable` and
      `retry_info`. It audits one beyond the share of its bootstrap certificate once per certificate
      and window as `enrolment.refused`, with the reason.
    - The moves of one Host hold at most one entry, beside the share of a bootstrap certificate.
    - Neither bound ever refuses a re-sent CSR that already has its entry.
    - On approval the Server signs the CSR
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)). It offers the
      certificate on that connection the way it offers any certificate, and the Agent then
      reconnects with it.
    - On rejection the Server answers the CSR `BadRequest`. It closes an enrolment connection, and
      leaves the member's connection of a rejected move open.

15. **A request the enrolment listener admits is an enrolment request like any other.**
    - From the admission on, clauses 14, 16 and 17 hold as for an enrolment connection. The Server
      reads only a CSR, files it under its key, and an operator approves or rejects it.
    - The requester of the request is the token, by its id, beside the peer's address. The queue and
      the audit entry `enrolment.queued` name it.
    - `max_pending_per_bootstrap` bounds the requests of one token as of one bootstrap certificate.
    - A key the token files counts toward `max_hosts` when it enters the queue. A rejected key still
      counts.
    - An approval signs the CSR with the token's subject values, as it signs with a bootstrap
      certificate's. A key rejected for good stays rejected, whichever way it asks.
    - On approval the Server offers the certificate on that connection.
    - The Client then reconnects to its `endpoint` with it, as after an enrolment by bootstrap
      certificate.

16. **Pending requests are listed and decided through the REST API, by the values that will be
    carried.**
    - `GET /api/v1/enrolments` lists each pending request with:
      - its id, its arrival time and the peer address;
      - the SHA-256 fingerprint of its public key;
      - the bootstrap certificate's fingerprint and serial (`bootstrap_serial`), in the lowercase
        hex without leading zeros that `GET /api/v1/bootstrap-certificates` lists;
      - the six subject values an approval would carry, read under the approval's rules
        ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)). Where those rules refuse
        them, it lists `subject_refusal` instead: the reason, naming the attribute. The operator
        sees before pressing Approve what the certificate will carry or why it will be refused.
    - The list does not carry the CSR's subject, which is neither trusted nor carried.
    - The Server derives both serials with one function, so a request carrying a certificate it
      issued names that entry.
    - `POST /api/v1/enrolments/{id}/approve` and `POST /api/v1/enrolments/{id}/reject` decide one
      request. Both are body-less `POST` acts under the cross-site rule of the Operator plane
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)).
      - The Server answers `404` to an approval of an id no request waits under, whether unknown,
        decided or expired.
      - It answers `204` to a rejection of an id the queue does not hold, with the window open or
        closed: the key is rejected before its request arrives (clause 27).
      - It answers `400` to an id that is not 64 lowercase hexadecimal digits, the form of a key's
        fingerprint.
      - It answers `404` to a rejection of a request the queue holds decided.
      - The Server audits each rejection as `enrolment.rejected`. Its `queued` says whether the
        queue held the request.
    - The Client logs its request's public-key fingerprint, so an operator can match a pending
      request to a host.
    - Renewal by an Agent that holds a certificate from the client CA stays automatic
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)) and never
      enters the queue. The one exception, once the deferred move of the fleet to ML-DSA is under
      way, is a move that the Server does not sign at once
      ([SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md)).
    - The list and the Enrolments tab show such a move with its fields of
      [SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md). An enrolment's entry
      carries the `kind` `enrolment` and keeps its fields. The same routes decide both kinds.

17. **A certificate proves membership and its host, and carries its bootstrap certificate's
    subject values.**
    - The Server does not require the subject to match `instance_uid`, `service.instance.name`, or
      anything else an Agent reports.
    - The request dictates neither the certificate's subject nor its powers. The Server sets the
      subject to:
      - the six attributes of clause 1, copied from the bootstrap certificate an approval reads
        ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)) or from the certificate a
        renewal renews (clause 18);
      - the common name the rule of the fleet's certificate names derives
        ([OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md)).
    - The Server signs a client-authentication leaf only: `CA:FALSE`, `digitalSignature`,
      `clientAuth`. It drops every requested SAN and puts in one of its own, the URI
      `urn:opamp-fleet:host:<id>`.
    - The Server still searches the CSR's subject for claims
      ([SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md)) and never
      copies it.
    - The host is minted when an operator approves an enrolment and carried on by every renewal
      ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)).
    - A certificate the register of signed certificates does not hold gets a host at its first
      renewal. That host is derived from its issuer and serial, whether or not its SAN names one.
      This holds in every build (the human, 2026-12-05). A move to ML-DSA from a chain rooted in
      such a certificate waits for an operator
      ([SEC-post-quantum-hybrid §43](SEC-post-quantum-hybrid.md)).
    - An `instance_uid` is spoken for by the host whose certificate first reported it:
      - A connection that presents another host's certificate and reports for it is re-keyed
        through `AgentIdentification` to an identity of its own.
      - A CSR in that message may not claim the old one.
      - A re-key an Agent asks for keeps its host.
    - A host holds at most three valid certificates at a time and speaks for at most 256
      `instance_uid`s.
    - A Gateway carries other hosts' Agents, so an operator marks it as one with
      `PUT /api/v1/hosts/{host}/gateway`. Its certificate then speaks for any Agent. Behind it,
      membership alone applies.
    - `GET /api/v1/hosts` lists each host, whether it is a Gateway, what it speaks for and how many
      valid certificates it holds.

18. **A renewal carries the predecessor's values unchanged.**
    - A renewal ([CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)) of a certificate
      the register holds copies the six attributes from that certificate's register entry.
    - A renewal of any other certificate copies them from the certificate it renews, and only from
      it.
    - It does not apply the rules of clause 1 again, so a host whose certificate was provisioned
      before them still renews.
    - A value its encoding cannot hold fails the renewal.
    - The Server checks that the new certificate carries exactly those values.
    - A Host's subject values change only through a new enrolment.

19. **`[client_ca] validity_days` runs from 1 to 90.**
    - The Server must refuse a value above 90 at startup.
    - The refusal must name `[client_ca] validity_days` and the bound of 90.
    - The default of 30 and the refusal of `0` stay as
      [SEC-admission-bootstrap-ca-optional §8](SEC-admission-bootstrap-ca-optional.md) decides
      them.

20. **The bound holds for both client CAs.** The ML-DSA client CA takes the same `validity_days`
    ([SEC-post-quantum-hybrid §35](SEC-post-quantum-hybrid.md)), so the one refusal
    bounds the classical and the ML-DSA-65 client certificate.

21. **The Server refuses and never adjusts.** The Server must not shorten a value it is given. It
    must issue for exactly the `validity_days` it accepted.

22. **The bound is one constant in the Server's configuration.** The constant must cite Q-7. It
    must not be shared with the bootstrap certificate's cap, whose reason is its own.

23. **The upgrade says it before it breaks.** The upgrade notes of the manual and the changelog
    must name the refusal and the fix: lower `validity_days` to 90 or less before upgrading.

24. **Issuance adds `rcgen`, `time`, `x509-parser` and `p12-keystore`, and no system
    dependency.**
    - `rcgen`, with the features `crypto`, `ring`, `pem` and `x509-parser` stated, generates the CSR
      and signs it.
    - `time` expresses validity.
    - `x509-parser` reads a certificate's validity for the renewal window.
    - The `ring` backend is the provider
      [SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md) already
      installs, so no OpenSSL and no cmake enter the build. `ring` compiles C and assembly in its
      build script, so a C compiler is needed either way. What this keeps is the absence of system
      libraries.
    - `p12-keystore` is pinned exactly, with `default-features = false`, so its `pbes1` feature with
      `rc2` and `des` is not linked. It writes the PKCS#12 file in the Server and reads it in the
      Client. It is pure Rust on the RustCrypto crates. It handles the password-based encryption
      only, and the TLS handshake stays on `ring`.
    - For ML-DSA, the Server reaches `x509-cert` and `ml-dsa` through `hivevm-pki`, which takes
      them behind its `post-quantum` feature
      ([SEC-post-quantum-hybrid §32](SEC-post-quantum-hybrid.md),
      [SEC-post-quantum-hybrid §1](SEC-post-quantum-hybrid.md)). `x509-cert` builds every
      ML-DSA certificate and reads every ML-DSA CSR.
    - `dialoguer` gains its `password` feature for the hidden question. Its one dependency,
      `zeroize`, is already in the tree.

25. **Beside the program is the directory of the running executable, unless `--fleet-files` names
    another.**
    - The install reads the directory from the operating system (`std::env::current_exe`) before
      the program is staged. It is therefore where the operator ran the program from.
    - `service install --fleet-files <dir>` names the directory the install looks in instead, for
      all of the fleet's files, with or without `--interactive`. Wherever this ADR or
      [CLT-installed-service-and-layout](CLT-installed-service-and-layout.md) says "beside the
      program", that directory is meant when the flag is given.
    - A `<dir>` that is not a readable directory fails the install before anything is written,
      naming the flag.
    - The install never looks in both.
    - A file counts only when it is a readable regular file under its exact name.
    - **A bootstrap identity** is either the bootstrap pair, `bootstrap.pem` with
      `bootstrap-key.pem`, or `bootstrap.p12`. Wherever a text names a "bootstrap pair" for the
      install, a bootstrap identity is meant.
    - The bootstrap pair counts only as a pair. The install names one of the two alone in a warning
      and does not use it.
    - When `bootstrap.p12` and any file of the pair lie there together, a warning names them and
      the install uses none of them. The install therefore never guesses which identity is meant.
    - `package-signing-key.pub` counts when its content, trimmed, is 64 hexadecimal digits. The
      install names any other content in a warning and does not use it.

26. **The Client reads a `bootstrap.p12` bounded and in memory.**
    - The Client refuses a file over 64 KiB before it reads it.
    - The file must decrypt and pass its MAC under the password.
    - It must use only the schemes of the family of clause 4: PBES2 with PBKDF2-HMAC-SHA-2 and AES.
      No PBES1, RC2 or 3DES.
    - It must hold exactly one private key with the one certificate whose public key matches it.
    - The Client refuses anything else, naming the file.
    - The Client holds the key and the certificate in memory for the enrolment and never writes the
      decrypted key to disk.
    - The one exception is `service install --no-wait`
      ([CLT-install-uninstall-scripts §13](CLT-install-uninstall-scripts.md)). It leaves the opened
      certificate and key in the state directory for the service to enrol with. The service deletes
      them once the issued certificate is stored, and `service uninstall` deletes them too.
    - The identity the enrolment then makes and stores is the Client's own (clause 14), as with the
      pair.

27. **The questionnaire asks only what has no useful default on a fresh host, and offers no answer
    the Client would refuse.** It asks:
    - for the Server `endpoint`, suggesting `wss://127.0.0.1:4320/v1/opamp`.
      - It refuses a `ws://` or `http://` endpoint unless its host is a loopback IP literal,
        `127.0.0.1` or `::1`. A host name is never loopback, `localhost` included.
      - It then asks again, with a message saying that beyond the loopback the endpoint must be
        `wss://` or `https://`;
    - for the Agent `name`, reported as `service.instance.name`;
    - for the CA certificate of the Server, written as `[tls] ca_file`, for every `wss://` or
      `https://` endpoint, without a question before it;
    - for the bootstrap identity, only while the Client is not enrolled, that is while its state
      directory holds no certificate the Server issued.
      - It asks first for the bootstrap certificate, a PEM certificate or a PKCS#12 file.
      - It reads a path ending in `.p12` or `.pfx` as PKCS#12. It asks for the password next, with
        input hidden, unless `--bootstrap-password-file` gave it (clause 29). It asks again for a
        password the file does not open under.
      - It reads any other path as PEM, and asks for its private key next;
    - for the package verification key, written as `[packages] verification_key`. It accepts an
      empty answer. The install then says that the Client installs no package, its own update
      included, until a key is configured.

    **Each question's default is what the file holds, else what lies beside the program**
    (clause 25), else none. The password has no default.
    - The questionnaire neither copies the bootstrap identity nor writes it into the file. It enrols
      with it directly against the Server, after the file is written:
      - it connects with the identity where it lies and sends the CSR (clause 14);
      - it prints the request's key fingerprint and waits until an operator approves it;
      - it stores the issued certificate in the state directory, where the Client looks for it
        first.
    - An interrupted wait leaves the written file and registers nothing. Running the install again
      resumes the request in flight and prints its fingerprint.
    - A rejected request stays rejected for its key, and the wait goes on until it is interrupted.
      Removing the pending key and request from the state directory starts a fresh request with a
      new key, which no rejection names.
    - On an enrolled Client the questionnaire asks for no file of the identity: the Client renews
      what it was issued.
    - A certificate already issued by the Server's client CA goes in `[tls] cert_file` and
      `key_file`, by editing the file.
    - The identity is required while it is asked. The questionnaire asks again for a path that names
      no readable file, here or for the CA.

    **The answered CA is copied beside the written file**, as `server-ca.pem`.
    - The copy grants no access to group or others on Unix, and the file names the copy.
    - A copy left by an earlier answer is replaced.
    - The copy is handed over to the service account with the file, as the install hands over the
      configuration
      ([CLT-service-accounts-sysusers-network §1](CLT-service-accounts-sysusers-network.md)).
    - The questionnaire asks nothing about the self-update. The file carries
      `[packages] self_update = true`, and the verification key decides whether that takes effect
      ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).
    - Everything else is written as commented defaults.
    - No question asks for a credential, and no written file has an `[auth]` section. A leftover
      `[auth]` section is kept and ignored.
    - The bootstrap password is not a credential of either plane. It opens a file on the host and is
      never sent.

    **A rejected key stays rejected beyond its window and on every instance.**
    - The Server keeps the rejected keys durably: in `data_dir/enrolment.json` with the filesystem
      store, and in a table of their own with PostgreSQL.
    - Neither a close of the window nor its end drops them.
    - The Server answers a request for a rejected key as rejected and does not list it.
    - An approval refuses a rejected key even where the queue holds its request waiting, so the
      Server never signs a rejected key.
    - No route lifts a rejection. The keys grow only by an operator's rejections.

28. **`service install --endpoint <URL>` writes the first configuration without a terminal, with
    what lies beside the program.**
    - It writes the file `--interactive` writes, through the same renderer, with the endpoint given
      rather than asked: the same shape, mode `0600`, never overwriting an existing file.
    - Before anything is written, it validates the endpoint by the rule the Client applies to its
      endpoint at startup. It refuses a `ws://` or `http://` endpoint whose host is not `127.0.0.1`
      or `::1`, naming the setting. `localhost` is no exception.
    - It conflicts with `--interactive` and carries the self-update answer
      ([CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md)).
    - For a `wss://` or `https://` endpoint it copies a `server-ca.pem` beside the program and
      writes it as `[tls] ca_file`, as the questionnaire's answer would be. Beside the program
      means in the directory `--fleet-files` names, when given (clause 25). It writes a
      `package-signing-key.pub` beside it as `[packages] verification_key`.
    - It prints each file it takes.
    - It has no flag naming the CA file or the client identity one by one. `--fleet-files` names
      the one directory the fixed names are looked up in. `--bootstrap-password-file` (clause 29)
      names the password of a `bootstrap.p12`, which is not a credential.
    - It takes no credential, since there is none.
    - The installers do not write TOML themselves.
    - **The same rule binds every default an installer supplies.** No installer writes, prefills or
      prints a value the Client would refuse at startup. None writes a setting that stands in for a
      client certificate.

29. **A non-interactive install enrols with a bootstrap identity it finds.**
    - The install enrols when all of these hold:
      - the configuration, written by `--endpoint` or already on disk, has a `wss://` or `https://`
        endpoint;
      - the Client is not enrolled;
      - a bootstrap identity lies beside the program.
    - Without `--no-wait` it enrols as the questionnaire does (clause 27). It prints the request's
      key fingerprint, waits until an operator approves it or the wait is interrupted, and stores
      the issued certificate. It needs no terminal.
    - With `--no-wait` it leaves the enrolment to the service, as
      [CLT-install-uninstall-scripts §13](CLT-install-uninstall-scripts.md) decides.
    - An installer that runs the program without `--no-wait` from a directory holding a bootstrap
      identity therefore waits for an approval. One that runs it from where none lies does not.
    - **For `bootstrap.p12` the password comes from
      `service install --bootstrap-password-file <path>`:** the file's first line, with a trailing
      `\n` or `\r\n` removed.
    - The install reads that file once and neither copies, changes nor removes it.
    - A `bootstrap.p12` taken without the flag, or a file it does not open under, fails the install
      before anything is written, naming the flag. The flag with no `bootstrap.p12` to open fails
      the same way.
    - The flag names a password, not an identity or a credential.
    - There is no environment variable and no command-line value for the password.

30. **A host installed from a Linux package enrols in a step after the package.**
    - The post-install of the `.deb` and the `.rpm` runs `service install` from the payload path,
      as the install of the Linux packages states
      ([CLT-service-accounts-sysusers-network §4](CLT-service-accounts-sysusers-network.md)).
      It finds no fleet files and enrols nothing. So `apt` and `dnf` never wait for an approval.
    - The step the post-install prints enrols the host
      ([CLT-service-accounts-sysusers-network §9](CLT-service-accounts-sysusers-network.md)).
      That step runs interactively, or as a script. The script puts the fleet's files in a
      directory, names it with `--fleet-files`, and runs the non-interactive install of clause 29:

      ```console
      sudo opamp-fleet service install --endpoint wss://<server>/v1/opamp \
        --fleet-files /root/fleet --bootstrap-password-file /root/fleet/bootstrap.pass
      sudo systemctl start opamp-fleet
      ```

    - That step waits for the operator's approval as clause 29 states. A configuration-management
      tool runs it as a task that may wait.
    - Removing the directory afterwards is the script's.
    - The `.msi` enrols in its own way.
      [CLT-install-uninstall-scripts §13](CLT-install-uninstall-scripts.md) and
      [CLT-install-uninstall-scripts §14](CLT-install-uninstall-scripts.md) decide it: the install
      leaves
      the bootstrap identity to the service, and the service enrols when it starts.

31. **The Client enrols with a token from a file.**
    - `[enrolment] token_file` in `supervisor.toml` names the file. `[enrolment] endpoint` names the
      enrolment listener's URL, `wss://` or `https://`. A `ws://` or `http://` URL is accepted on a
      loopback IP literal alone, as for `endpoint`.
    - With `token_file` set, `[tls] cert_file` and `key_file` are not required. Naming both a token
      and a bootstrap pair fails startup, naming the keys.
    - The Client reads at most 256 bytes from the file. It refuses the file, naming it:
      - on Unix, when its own account does not own it or others can read or change it;
      - on Windows, when its access list opens it to anyone beyond the Client's account, SYSTEM and
        the Administrators. The Client does not check who owns the file there (the human,
        2026-12-10).
    - The Client sends the token to `[enrolment] endpoint` alone, and only on an enrolment request.
    - Once it has connected to `endpoint` with its issued certificate, the Client deletes the token
      file. A file it cannot delete is logged as a warning, naming the file.
    - `service install --enrolment-token-file <path> --enrolment-endpoint <URL>` writes the keys and
      copies the token into the state directory as `enrolment-token`, readable by the Client's
      account alone. The questionnaire offers the token as a second way beside the bootstrap pair.
    - The install does not enrol with a token. The service enrols once the operator starts it.
    - `service uninstall` deletes the copy.

**Out of scope:**

- A PKCS#12 file for anything but a bootstrap certificate: the Client's issued identity, the
  Server's or a Gateway's certificate, and the `pki` commands of `opamp-fleetctl`.
- Changing the password of a kept PKCS#12 file, or making one for a certificate issued without a
  password; the operator issues a new certificate.
- A strength rule for the password beyond its length, and a password the Server generates.
- Removing `bootstrap.p12` or the password file from the host after enrolment, as
  [CLT-installed-service-and-layout](CLT-installed-service-and-layout.md) leaves it for the pair.
- Reading a PKCS#12 file made by another tool beyond what clause 26 accepts.
- Asking anything in a package's post-install, or preseeding answers through debconf or RPM
  macros.
- Deleting host certificates or their register entries; deleting a valid, unrevoked bootstrap
  certificate; removing revocation-list entries automatically once the certificate has ended,
  which the revocation list's own rules govern
  ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)).
- Subject attributes beyond the six.
- Per-host values (an inventory number, a hostname), which a bootstrap certificate shared by many
  hosts cannot carry.
- Changing a Host's values without a new enrolment.
- Authorization by subject values.
- The ETSI EN 319 412-1 semantics of `organizationIdentifier` (`VATAT-…`), which a private fleet
  PKI does not need.
- A rate per bootstrap certificate, as opposed to a share of the queue; a bound per bootstrap
  certificate on how many hosts it may enrol in all.
- Enrolment by token through a Gateway; a Gateway still admits no peer without a certificate.
- A token for a single host that replaces the approval.
- Retiring the bootstrap certificate.
- The operator's own credential on the Operator plane.
- The life of a bootstrap certificate, which
  [OPS-operator-program-fleetctl §14](OPS-operator-program-fleetctl.md) bounds.
- The default of 30 days for a client certificate, and the point of renewal.
- Certificates an operator provisions by hand in `supervisor.toml`, which the Server does not
  issue.

## Latitude

None.

## Alternatives considered

- **Issuing without a password, the pair handed out once as PEM in the response and held by the
  page.** It needs no password to be passed on, and the Server keeps nothing. But the private key
  then travels unencrypted in an HTTP answer and sits in the page's memory. A closed tab costs a
  new certificate, and nothing is left to download in a later session. With the password required
  the key never leaves the Server unencrypted, and `opamp-fleetctl pki p12-extract` gives a host
  the PEM it may need.
- **Handing out both the PKCS#12 file and the PEM key.** The key would again leave in the clear,
  and the password would protect a copy nobody needs.
- **One PEM file holding the certificate and the key.** One file, no new dependency, but the key
  still travels in the clear, and the Server keeps nothing to download again.
- **An encrypted PKCS#8 key (`ENCRYPTED PRIVATE KEY`) beside the PEM certificate.** It encrypts the
  key with the same PBES2 scheme, but stays two files, and few operator tools import it as one
  identity the way they import PKCS#12.
- **The `p12` crate.** It reads and writes only the legacy schemes (RC2, 3DES, SHA-1 MAC), which
  OpenSSL 3 no longer writes by default.
- **OpenSSL's PKCS#12 support.** OpenSSL is banned from the build
  ([SEC-tls13-transports-bounded](SEC-tls13-transports-bounded.md), `deny.toml`).
- **The Server keeps the PEM key and hands it out again.** It would hold plaintext keys of every
  valid bootstrap certificate. The kept PKCS#12 file is useless without a password the Server
  never stores.
- **The Server keeps the password, or derives it.** Whoever reads the Server's state would then
  open every kept file, and the password would protect nothing the directory's mode does not.
- **The Server keeps nothing, and the operator keeps the `.p12`.** The deciders chose that the
  file stays downloadable in later sessions.
- **The server CA inside the PKCS#12 file.** Tools read further certificates in a PKCS#12 file as
  the chain of its key's certificate and import them as intermediate or root authorities; the
  server CA belongs to no such chain. It outlives the bootstrap identity, so the install would have
  to extract and keep it anyway, and the Server would deliver the anchor that verifies itself.
- **A password of 12 to 128 characters.** The stronger file, but operators found it too long for a
  password read out and typed by hand per host.
- **A password of 4 to 128 characters.** Short enough to read out, and an operator asked for it.
  Four characters of printable ASCII have about 8.1 × 10⁷ values. Under PBKDF2-HMAC-SHA-256 at
  600 000 iterations a leaked file opens in hours of GPU time. Whoever opens it files enrolment
  requests that take places in the queue and may arrive through Gateways, so the operator's
  approval would be the only barrier left. Eight characters have about 6.6 × 10¹⁵ values, out of
  practical reach of an offline attack on one file, and are still short enough to read out.
- **4 characters, with a warning below 12 in the UI and the API.** It keeps the choice and states
  the risk each time; the length rule itself decides instead.
- **A password the Server generates and shows once.** Strong without a choice to type, but the
  operator still has to carry it to the host, and the issuing route would return a secret. Left
  open.
- **The password from an environment variable or a command-line value.** A command line is
  visible in the process list. An environment variable is inherited by every child, the
  Supervisor's Managed Processes included, and readable under `/proc/<pid>/environ`.
- **The service enrols with a `bootstrap.p12` named in `supervisor.toml`** (`[tls] bootstrap_p12`,
  `bootstrap_password_file`). `apt install` alone would then do. But the password file lies beside
  the configuration, readable by the service account, for as long as nobody removes it, and the
  password protects nothing the file's mode does not. Enrolling with the pair named in
  `supervisor.toml` is rejected as well. Where the service enrols when it starts, it does so with
  an identity the install opened and left in the state directory, never with a password
  ([CLT-install-uninstall-scripts §14](CLT-install-uninstall-scripts.md)).
- **Preseeding the post-install (debconf, RPM macros).** debconf exists for the `.deb` only and
  keeps its answers in its database. The post-install would wait for the approval while it holds
  the package database.
- **`service install --endpoint` writes what the loader merely parses, and the security rule waits
  for the start.** The operator would learn at the first start, on a host nobody watches, what the
  installer could have refused while they were at the keyboard.
- **A fixed directory such as `/etc/<PRODUCT_NAME>/bootstrap/` that the install also searches.** It
  saves one flag, but makes the install look in two places, and a forgotten identity there would
  enrol the next install unasked.
- **Deleting the revocation with a deleted entry.** A certificate still valid could enrol again
  the moment its row disappeared.
- **Deleting a valid certificate as well, revoking it on the way.** One press would do two
  irreversible things; two presses keep revocation the deliberate act it is.
- **Hiding revoked rows in the UI only, behind a filter.** The record would keep the entries the
  operator wanted gone, and a script would still see them. The REST API is the integration
  contract (G-5).
- **Organization and organizational unit optional.** A bootstrap certificate could then name no
  customer. `fleet.host.organization` and `fleet.host.site` would be missing on some Hosts, and a
  Selector on them would silently skip those. The deciders made both required.
- **O and OU only.** Enough for customer and site, but the deciders wanted the location and a
  customer number optional beside them.
- **Free key-value pairs as SAN URIs (`urn:opamp-fleet:attr:<key>=<value>`).** They extend without
  bound and map one-to-one onto labels. But they are not standard, other tools do not show them as
  a subject, and they invite per-host values into a certificate shared by many hosts.
- **A private extension under an enterprise OID.** It can carry anything, but needs a Private
  Enterprise Number, and nothing outside this project reads it.
- **`serialNumber` (2.5.4.5), `street`, `postalCode`, `title`, `description`, personal names or an
  e-mail address.** Each is either per host, unstable, free text, or personal data that would land
  in every certificate and audit line.
- **Copying the values from the CSR.** The host chooses them, so a host could name any customer.
- **Storing the values on the Host only, not in the certificate.** Simpler to issue, but the
  certificate would no longer say whom it belongs to, and a Host record rebuilt from the register
  would lose them.
- **Skipping the check at approval and trusting the bootstrap CA.** A foreign bootstrap CA may
  write anything. A refusal that names the attribute costs one re-issue.
- **A small fixed bound on the queue per certificate, such as 16.** It stops a flood sooner, but a
  bootstrap certificate handed to one site could not enrol more than 16 hosts in one window.
- **No bound per certificate, relying on revocation.** Revoking the certificate withdraws its
  waiting requests and ends the flood, but only once an operator sees it, and every honest host is
  refused until then.
- **A bound per peer address.** Hosts behind one NAT or one Gateway share an address, and one
  attacker can use many. The certificate is what the Server can count reliably.
- **A larger queue.** It moves the bound but does not stop one certificate from taking all of it.
- **No decision.** The key travels in the clear, a closed tab costs a new certificate, a scripted
  install of a PKCS#12 identity is impossible, and a host certificate says nothing about whom it
  belongs to.
- **The host sends a CSR for its bootstrap certificate.** No key travels. But the bootstrap
  certificate exists because the host has no channel to the Server yet, and one bootstrap
  certificate per customer is handed to many hosts.
- **The UI lists and revokes, and issuing stays with the API.** The private key never passes
  through a browser. But it reaches the operator's machine either way, in an HTTP response read by
  `curl` or by the page, and the operator who approves leaves the tab to issue.
- **A free-form subject as an RFC 4514 string.** Shorter to specify, but it lets any attribute type
  and encoding into the certificate, which the Server then shows back and compares. A fixed set of
  named fields is what an operator fills in a form.
- **The CSR's subject in the host certificate, or the client CA's O and OU in every host
  certificate.** The first shows the Agent's name in the register, but that name is self-asserted,
  and the register already lists the host and the `instance_uid` of each certificate
  ([SRV-state-stores-contract-pair §9](SRV-state-stores-contract-pair.md)). The second repeats the
  issuer in the subject and takes the place the bootstrap certificate's subject is carried into.
- **An enrolment request matched to its bootstrap certificate by the certificate's
  fingerprint.** The record would keep the SHA-256 of the whole certificate as well. But the
  operator revokes and reads the audit by serial, so the fingerprint is a second name for the same
  entry (clause 16).
- **A rejection held by the queue alone, forgotten when its window closes, and a rejection of an
  id the queue does not hold answered `404`.** The same key could wait again in the next window. A
  database restored from before an approval would let the host's repeated request be signed anew.
  The operator could not refuse a key before its request arrives. Rejected; clause 27 keeps the
  rejected keys durably, and clause 16 rejects a key the queue does not hold.
- **The token on the Agent plane, with its client certificate made optional.** No extra port. But
  `/v1/opamp` would then hang on a check above the handshake. One mistake there would admit a peer
  without a certificate as an Agent. The human chose the listener of its own.
- **The token on the Operator plane.** No extra port either. But hosts would have to reach the
  Operator plane, which is often reachable only by the operators.
- **A token for one host, used once.** It binds more tightly. But automation would need to fetch
  and deliver one token per host, and the approval already stops a stranger. `max_hosts = 1` gives
  the same where an operator wants it.
- **A token that replaces the approval.** It enrols without an operator. The human requires the
  approval. A token intercepted on the way would enrol a stranger unseen.
- **The token in place of the bootstrap certificate.** Less code, but a break for every rollout
  that delivers `bootstrap.p12`. The human keeps both.
- **A token with a password hash such as Argon2.** It slows a guess of a low-entropy secret. A
  secret of 32 random bytes cannot be guessed, so SHA-256 is enough, and the listener does not pay
  for a slow hash on every refused request.
- **A token the Server can show again.** It would need the secret in clear or encrypted on the
  Server. The operator issues a new one instead.
- **Clamp a client certificate's longer life to 90, with a warning.** The Server would start, and
  Q-7 would hold. An operator's explicit value would be overridden, and a warning in a startup log
  is easily missed. The certificate would then end earlier than the configuration says, and nobody
  reading the file would know.
- **Warn only about a longer life.** The Server would start and issue as configured. Q-7 says a
  certificate *shall* end within 90 days, and a warning lets one live longer.
- **Carry the bound by superseding the admission record.** That record decides admission, the
  Operator plane's guard, the revocation list and where the CA keys live. Restating all of it to
  add one bound is heavy, and a normalization restates the record anyway.
- **Share `MAX_VALIDITY_DAYS` of the bootstrap certificate.** One number would serve both. The
  bootstrap cap follows from a request on the Operator plane, the client certificate's bound from
  Q-7. A change of one would silently move the other.

## Sources / Prior art

- [SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) (admission, the
  Operator plane, revocation), [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)
  (approval through a proved bootstrap certificate, renewal, enrolment through a Gateway),
  [CLT-installed-service-and-layout](CLT-installed-service-and-layout.md) and
  [CLT-service-accounts-sysusers-network](CLT-service-accounts-sysusers-network.md) (the installed
  service
  and the Linux packages), [CLT-install-uninstall-scripts](CLT-install-uninstall-scripts.md) (the
  `.msi` and the service that enrols when it starts),
  [SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md) (the record of issued
  bootstrap certificates),
  [OPS-operator-program-fleetctl](OPS-operator-program-fleetctl.md) (certificate names,
  `pki p12-extract`), [SEC-audit-records-chained](SEC-audit-records-chained.md) (the audit
  record).
- RFC 7292, PKCS #12 v1.1: <https://www.rfc-editor.org/rfc/rfc7292>. RFC 8018, PKCS #5 v2.1
  (PBES2, PBKDF2): <https://www.rfc-editor.org/rfc/rfc8018>.
- RFC 9579, PBMAC1 in PKCS #12, obsoleted by RFC 9879: the MAC this ADR does not use, since
  `p12-keystore` 0.4.1 has no PBMAC1 in its source: <https://www.rfc-editor.org/rfc/rfc9579>.
- OpenSSL 3.0 `openssl-pkcs12(1)`, read from the manual page of OpenSSL 3.0.22: AES-256-CBC with
  PBKDF2 and a SHA-256 MAC are the defaults, at 2048 iterations; RC2 and 3DES are the `-legacy`
  option. <https://docs.openssl.org/3.0/man1/openssl-pkcs12/>
- OWASP Password Storage Cheat Sheet: PBKDF2-HMAC-SHA-256 at 600 000 iterations. It slows each
  guess, but does not make a small value space large. Recalled, not re-read for the password rule.
  <https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html>
- NIST SP 800-63B, section 5.1.1.2: a memorized secret of at least 8 characters, unless the
  verifier rate-limits online guessing. Recalled, not re-read.
- `p12-keystore` 0.4.1, read from its published crate
  (<https://crates.io/crates/p12-keystore/0.4.1>, <https://github.com/ancwrd1/p12-keystore>):
  MIT or Apache-2.0; Rust 1.85; writes `PbeWithHmacSha256AndAes256` with an HMAC-SHA-256 MAC by
  default, 10 000 iterations unless set; refuses MAC, PBES1 and PBKDF2 iteration counts above
  1 000 000 on import (0.3.2); `pbes1` is a default feature that pulls `rc2`, `des` and `cbc`.
- A probe crate depending on `p12-keystore = "=0.4.1"` with `default-features = false`, compared
  by `cargo tree` against this workspace: 21 crates are new (`p12-keystore`, `pkcs12`
  0.2.0-pre.0, `cms` 0.3.0-pre.1, `pkcs5`, `pkcs8`, `spki`, `der`, `der_derive`, `x509-cert`,
  `pem-rfc7468`, `pbkdf2`, `scrypt`, `salsa20`, `hmac` 0.13, `aes-gcm`, `aead`, `ctr`, `ghash`,
  `polyval`, `universal-hash`, `flagset`); `aes`, `cbc`, `sha1`, `sha2`, `rand` and `x509-parser`
  are already present at the same versions; `rc2` and `des` are absent.
- `dialoguer` 0.12: the feature `password` enables `Password` and depends on `zeroize` only.
- ITU-T X.520 / RFC 5280: the attribute types C, ST, L, O, OU and organizationIdentifier
  (2.5.4.97); `countryName` as a two-letter `PrintableString`.
- ETSI EN 319 412-1, section 5.1.4: the structured semantics of `organizationIdentifier` for eIDAS
  certificates, which this decision does not adopt.
- ISO 3166-1 alpha-2 for the country codes.
- Kubernetes, *TLS bootstrapping* —
  <https://kubernetes.io/docs/reference/access-authn-authz/kubelet-tls-bootstrapping/>: a kubelet
  authenticates with a bootstrap token to submit a CSR, an outside process, possibly a person,
  approves it, and the kubelet then uses its own key and signed certificate. The page does not say
  how the token travels.
- Kubernetes, *Authenticating with bootstrap tokens* —
  <https://kubernetes.io/docs/reference/access-authn-authz/bootstrap-tokens/>: a token of a public
  id and a secret, with an expiration.
- Elastic, *Fleet enrollment tokens* —
  <https://www.elastic.co/guide/en/fleet/current/fleet-enrollment-tokens.html>: a token that
  enrols many agents into a policy, revocable by the operator.
- SPIFFE/SPIRE, *Join tokens* —
  <https://spiffe.io/docs/latest/deploying/configuring/#join-token>: a single-use token that
  attests a node once.
- RFC 6750, *The OAuth 2.0 Authorization Framework: Bearer Token Usage* —
  <https://www.rfc-editor.org/rfc/rfc6750>: the `Authorization: Bearer` header, and that a bearer
  token is sent only over TLS.
- The five token pages above were fetched on 2026-12-06 and say what is written above.
- The number 90 of the client certificate's life is Q-7's.
- The code: `crates/fleet-server/src/trust/ca.rs` (the host certificate's subject is set, the CSR's
  discarded, and the life a client certificate is given),
  `crates/fleet-server/src/trust/bootstrap.rs` (`Subject`, and the cap `MAX_VALIDITY_DAYS`),
  `MAX_PENDING` and `submit` in `crates/fleet-server/src/trust/enrolment.rs`, where the bootstrap
  certificate's `CertId` is part of every request's `Requester`, `enrol` in
  `crates/fleet-server/src/agent_plane/agent_cases.rs`,
  the check of `[client_ca]` in `crates/fleet-server/src/trust/sections.rs`, and `RENEW_AFTER` in
  `crates/fleet-agent/src/connection/csr.rs`.

## Consequences

- Positive: the key leaves the Server only encrypted. An operator can hand the same bootstrap
  certificate to a second host, or download it again after closing the tab, without issuing a new
  one (G-17). The host has one file per identity, which operators' tools can also inspect.
- Positive: a scripted install of a PKCS#12 identity needs one flag and one file (G-11). A host
  installed from a `.deb` or `.rpm` is enrolled by configuration management with one command after
  the package, without the package manager waiting.
- Positive: a provisioning tool enrols a host by writing one string to a file, and the Server makes
  no key for an enrolment by token.
- Positive: the Agent plane keeps one rule, a client certificate in every handshake.
- Positive: every host still waits for an operator's approval, and an intercepted token shows up in
  the queue with its key's fingerprint.
- Positive: a host certificate says whom it belongs to, and the Host's subject values come from a
  certificate or token the Server issued; an Agent cannot forge a Selector on them. The enrolment
  queue shows the values that will be carried, not a name the host chose.
- Positive: one bootstrap certificate can block at most a quarter of the queue by default. Four
  certificates would be needed to fill it, and each can be revoked on its own.
- Positive: a rejected key is refused for good, on every instance. A database restored from before
  an approval keeps the window closed until the ids decided since the backup are rejected, and
  opens it after; none of those keys is signed again.
- Positive: a revoked certificate leaves the list in two presses instead of staying up to 90 days.
  It no longer counts toward the 10 000 entries, and every deletion is on the audit record.
- Positive: no setting makes host certificates long-lived. A key copied off a host opens nothing
  after at most 90 days, and a revoked certificate would have ended within the same bound anyway.
  Q-7 holds by a refusal a test decides, in the pattern of Q-1's refusals.
- Negative / trade-offs: the Server keeps key material, encrypted, for up to 90 days per bootstrap
  certificate. Whoever reads the kept files and guesses a password joins the enrolment queue. The
  8-character minimum and 600 000 iterations bound the guessing, and the operator's approval still
  stands between the queue and the fleet. An operator types the password per host.
- Negative / trade-offs: 21 crates enter the build, two of them pre-releases (`pkcs12`, `cms`).
  Every bump is reviewed as a dependency change (Q-3).
- Negative / trade-offs: the Client refuses a PKCS#12 file made by another tool with legacy
  schemes or a PBMAC1 MAC; such a file is re-exported with the defaults of OpenSSL 3.
- Negative / trade-offs: the password file of a scripted install lies on the host until someone
  removes it, as the pair does.
- Negative / trade-offs: a value fixed at issue stays until the host enrols again. A customer
  renamed means a re-enrolment of its hosts, or Deployments keyed on `organization_identifier`
  instead of the name. A bootstrap certificate from a foreign PKI with a malformed subject cannot
  be approved; the operator issues one that fits. Certificates issued without subject values give
  Hosts with none until they enrol again.
- Negative / trade-offs: a site that enrols more than 256 hosts with one bootstrap certificate in
  one window waits for the operator to approve some, or raises the key.
- Negative / trade-offs: a host rejected by mistake enrols only with a new key, and the rejected
  keys are never pruned.
- Negative / trade-offs: a deleted entry's revocation lives on in the revocation list, where only
  `GET /api/v1/revocations` shows it. A pending request that still carries the certificate reads
  *not issued here*, which hides that this Server once issued it.
- Negative / trade-offs: a third listener and port, its TLS and its firewall rule. It is the first
  listener on which a peer without a certificate reaches the Server; Q-2 asks for its bounds and a
  fuzz target for the header.
- Negative / trade-offs: a token can reach a proxy or a log on its way. It serves a bounded number
  of hosts and ends within 90 days, but until it ends, a copy fills the queue with requests the
  operator has to reject.
- Negative / trade-offs: two ways in to test and document.
- Negative / trade-offs: a `server.toml` that names a client certificate life of more than 90 stops
  starting after the upgrade. The operator lowers the value before upgrading. Certificates already
  issued keep their life until they are renewed, and each renewal then issues for the new value.
- Negative / trade-offs: even at 90 days, a host that leaves just before its renewal has 30 days
  before its certificate ends. A host away longer must enrol again.
- Rollback: an older Server accepts any `[client_ca] validity_days`, so a downgrade starts with the
  lowered configuration as well as with the old one.
- Follow-ups: a view of the revocation list in the UI; a rate per bootstrap certificate, which
  enrolment through a Gateway needs, since all of its requests arrive from one address; a password
  the Server generates; enrolment by token through a Gateway; whether the bootstrap certificate
  retires once tokens serve every rollout.

## Enforcement

Tests that carry `Verifies: SEC-enrolment-bootstrap-or-token`:

- Issuing without `organization`, without `organizational_unit` or without `password` is `400`,
  naming the field. The answer to an issue never carries `private_key_pem` (clauses 1 and 3):
  `crates/fleet-server/tests/mutual_tls.rs`
  `issuing_without_a_customer_a_site_or_a_password_is_refused_naming_it`;
  `crates/fleet-server/src/trust/bootstrap.rs`
  `an_issue_without_a_customer_a_site_or_a_password_is_refused_naming_it`.
- Issuing writes the PKCS#12 file with no access for group or others. The download route returns
  a file that opens under the password and holds exactly the certificate and its key (clauses 3
  and 4): `crates/fleet-server/src/stores/fs/bootstrap.rs`
  `a_pkcs12_file_is_kept_owner_only_and_removed_with_its_entry`;
  `crates/fleet-server/tests/mutual_tls.rs`
  `a_bootstrap_certificate_issued_with_a_password_is_a_pkcs12_file_until_revoked`;
  `crates/fleet-protocol/src/pkcs12/file.rs`
  `a_sealed_file_opens_under_its_password_to_exactly_the_certificate_and_its_key` and
  `a_sealed_file_is_pbes2_with_aes_256_and_a_sha_256_mac`.
- `check_password` takes 8 and 128 characters. It answers 7 and 129 characters and a control
  character with its `400` text. The Server's issuing route answers `400` for a password of 7
  characters and issues one of 8 (clause 5): `crates/fleet-protocol/src/pkcs12.rs`
  `a_password_is_eight_to_128_characters_without_control_characters`;
  `crates/fleet-server/src/trust/bootstrap.rs`
  `a_password_of_eight_characters_issues_a_file_and_one_of_seven_nothing`;
  `crates/fleet-server/tests/mutual_tls.rs` `a_bootstrap_password_is_at_least_eight_characters`.
- Issuance and download write their audit entries
  ([SRV-state-stores-contract-pair §11](SRV-state-stores-contract-pair.md)), and neither entry nor
  any log line holds the password (clause 5): `crates/fleet-server/tests/mutual_tls.rs`
  `a_bootstrap_certificate_issued_with_a_password_is_a_pkcs12_file_until_revoked`.
- Issuing with all six attributes yields a bootstrap certificate whose subject holds them in the
  order of clause 1, with `country` as a `PrintableString`. A lower-case or three-letter country,
  an empty or 65-character value, a control character and an unknown key are each `400`
  (clause 1): `crates/fleet-server/src/trust/ca.rs`
  `a_bootstrap_certificate_holds_the_six_attributes_in_order_and_encoding`;
  `crates/fleet-server/src/trust/bootstrap.rs` `a_subject_takes_six_attributes_within_bounds`;
  `crates/fleet-server/tests/mutual_tls.rs` `a_subject_value_outside_the_rules_is_refused_400`.
- A foreign bootstrap certificate without OU is refused at approval with `409` naming
  `organizational_unit`. One from another CA with OU twice is refused at approval with `409`
  naming the attribute, and nothing is signed (clause 16, and the approval's rules of
  [CLT-modes-and-gateway-bounds](CLT-modes-and-gateway-bounds.md)):
  `crates/fleet-server/tests/mutual_tls.rs`
  `a_foreign_bootstrap_certificate_without_ou_is_refused_at_approval` and
  `a_foreign_bootstrap_certificate_with_ou_twice_is_refused_at_approval`.
- Approving a request copies the bootstrap certificate's values into the host certificate and
  ignores the CSR's subject (clause 17): `crates/fleet-server/src/trust/ca.rs`
  `a_host_certificate_carries_the_values_and_ignores_the_requests_subject`;
  `crates/fleet-server/tests/mutual_tls.rs`
  `an_enrolment_carries_the_bootstrap_subject_into_the_host_and_its_agents`.
- A renewal carries the predecessor's values unchanged (clause 18):
  `crates/fleet-server/tests/mutual_tls.rs`
  `a_renewal_carries_the_predecessors_values_unchanged`.
- `GET /api/v1/enrolments` lists the bootstrap certificate's subject values and no CSR subject
  (clause 16): `crates/fleet-server/tests/mutual_tls.rs`
  `an_enrolment_carries_the_bootstrap_subject_into_the_host_and_its_agents`.
- With `max_pending_per_bootstrap = 2`, a third request of one bootstrap certificate is answered
  `Unavailable` and audited. A request of another bootstrap certificate is still queued, and a
  re-sent request of the first certificate still joins its entry. `max_pending_per_bootstrap = 0`
  and `= 1025` fail startup naming the key (clause 14): `crates/fleet-server/tests/mutual_tls.rs`
  `one_bootstrap_certificate_holds_at_most_its_share_of_the_queue`;
  `crates/fleet-server/src/trust/enrolment.rs` `one_bootstrap_certificate_holds_at_most_its_share`;
  `crates/fleet-server/src/config.rs` `max_pending_per_bootstrap_runs_from_1_to_1024`.
- Every `Unavailable`, the full enrolment queue's included, carries a `retry_info` (clause 14):
  `crates/fleet-server/src/fleet/session.rs` `unavailable_tells_the_agent_when_to_retry`.
- A host speaks for at most 256 `instance_uid`s, counted in the database across instances
  (clause 17): `crates/fleet-server-ha/src/stores/postgres/ledger.rs`
  `a_hosts_bound_of_agents_is_counted_in_the_database` and
  `two_instances_binding_to_one_host_at_once_stop_at_the_bound`.
- Deleting a revoked entry answers `204`, removes the entry and its PKCS#12 file, writes
  `enrolment.bootstrap_deleted`, and leaves the revocation on the list: the certificate is still
  refused at the handshake. Deleting a valid entry answers `409` and an unknown serial `404`
  (clause 7). A refused audit answers `503` with the entry kept
  ([SRV-state-stores-contract-pair §11](SRV-state-stores-contract-pair.md)):
  `crates/fleet-server/tests/mutual_tls.rs`
  `a_revoked_bootstrap_certificate_is_deleted_from_the_list_and_stays_refused`;
  `crates/fleet-server/src/trust/bootstrap.rs`
  `a_revoked_entry_is_deleted_with_its_pkcs12_file_once`.
- `bootstrap.p12` is found beside the program; lying beside a file of the pair, neither is taken.
  With `--fleet-files <dir>` the files are found in `<dir>` and not beside the program, and
  `--endpoint` copies `server-ca.pem` from it. A `<dir>` that is no readable directory fails the
  install before anything is written (clauses 25 and 28): `crates/fleet-agent/src/config/init.rs`
  `a_bootstrap_p12_is_found_alone_and_never_beside_the_pair`.
- The Client refuses a file over 64 KiB before reading it, a wrong password, a PBES1 file, and a
  file with no key or a key without its certificate (clause 26):
  `crates/fleet-protocol/src/pkcs12/file.rs`
  `a_file_is_refused_when_large_without_a_mac_or_not_one_key_with_its_certificate`;
  `crates/fleet-protocol/tests/pkcs12_openssl.rs`
  `a_file_openssl_3_writes_by_default_opens_and_a_legacy_one_is_refused`.
- A non-interactive install with `bootstrap.p12` and `--bootstrap-password-file` enrols. Without
  the flag, or with the flag and no file, it fails before writing anything (clause 29):
  `crates/fleet-agent/src/config/init.rs`
  `an_unasked_install_opens_a_bootstrap_p12_with_the_password_file_or_fails`.
- The first step the post-install prints is the questionnaire, and its scripted form names
  `--fleet-files` (clause 30): `crates/fleet-agent/tests/linux_post_install.rs`
  `the_post_install_steps_ask_for_the_client_identity`.
- A fuzz target for the Client's PKCS#12 reader, `fuzz/fuzz_targets/pkcs12.rs`, runs in CI (Q-2).
- `cargo deny` keeps `rc2` and `des` out of the graph: a `[bans]` entry in `deny.toml` names them
  (clause 24).
- For clauses 16 and 27:
  - A request rejected in one window and sent again after the window closed or ran out is
    answered as rejected and not listed. This holds on the filesystem store, on PostgreSQL, on a
    second instance on the database, and after a restart.
  - A rejection of an id the queue does not hold answers `204` with the window closed, and its
    request is then refused.
  - A malformed id answers `400`.
  - An approval of a rejected key signs nothing, where its request still waits.
  - A rejection of a request an approval holds answers at once that it is being decided.

  The tests: [`enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs)
  `a_rejected_key_stays_refused_on_one_store_in_memory`,
  `a_rejected_key_stays_refused_on_the_filesystem`, `a_rejected_key_stays_refused_without_a_store`,
  `an_approval_signs_no_rejected_key`;
  [`postgres/enrolment.rs`](../../crates/fleet-server-ha/src/stores/postgres/enrolment.rs)
  `a_rejected_key_stays_refused_on_postgres`,
  `the_rejected_keys_hold_at_the_store_on_the_filesystem`,
  `the_rejected_keys_hold_at_the_store_on_postgres`,
  `an_approval_signs_no_rejected_key_on_postgres`,
  `a_rejection_of_a_request_held_by_an_approval_does_not_wait_for_it`;
  [`api.rs`](../../crates/fleet-server/src/operator_plane/api.rs)
  `an_id_not_queued_is_rejected_and_a_malformed_one_is_refused`;
  [`tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs)
  `an_unknown_request_is_not_approved_and_is_rejected_before_it_arrives`.

Further tests carry `Verifies: SEC-enrolment-bootstrap-or-token`:

- [`crates/fleet-agent/src/cli.rs`](../../crates/fleet-agent/src/cli.rs):
  `an_endpoint_and_interactive_are_refused_together` and
  `install_takes_an_endpoint_without_a_terminal`.
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `a_leftover_auth_section_is_ignored_with_a_notice`.
- [`crates/fleet-agent/src/config/init.rs`](../../crates/fleet-agent/src/config/init.rs):
  `a_bad_endpoint_is_refused_before_anything_is_written`,
  `a_complete_answer_writes_a_file_the_client_starts_with`,
  `a_copy_onto_itself_keeps_the_file_and_an_old_copy_is_replaced`,
  `a_password_file_gives_its_first_line_and_a_p12_path_is_known_by_its_extension`,
  `a_rendered_file_has_no_auth_section`, `an_endpoint_given_is_written_and_loads`,
  `an_endpoint_is_validated_by_the_loaders_own_rule`,
  `installer_answers_alone_fail_validation_and_stay_on_disk`,
  `the_answered_ca_is_copied_beside_the_configuration`,
  `the_bootstrap_pair_is_asked_only_before_enrolment`, `the_defaults_are_what_the_file_holds`,
  `the_server_ca_is_asked_for_where_tls_applies` and
  `the_suggested_endpoint_is_tls_on_the_loopback`.
- [`crates/fleet-agent/src/service/enrol.rs`](../../crates/fleet-agent/src/service/enrol.rs):
  `a_run_with_no_bootstrap_identity_enrols_nothing`.
- [`crates/fleet-agent/src/connection/tls.rs`](../../crates/fleet-agent/src/connection/tls.rs):
  `an_opened_bootstrap_p12_is_presented_until_the_client_is_enrolled`.
- [`crates/fleet-agent/tests/enrolment_e2e.rs`](../../crates/fleet-agent/tests/enrolment_e2e.rs):
  `a_bootstrap_p12_enrols_and_its_key_is_never_written` and
  `the_questionnaires_enrolment_stores_the_issued_certificate_and_copies_nothing`.
- [`crates/fleet-agent/tests/service_smoke.rs`](../../crates/fleet-agent/tests/service_smoke.rs):
  `a_wrong_bootstrap_password_fails_the_install_before_anything_is_written` and
  `an_install_enrols_with_a_bootstrap_p12_and_the_service_runs_on_the_issued_certificate`.
- [`crates/fleet-protocol/src/host/read.rs`](../../crates/fleet-protocol/src/host/read.rs):
  `a_certificate_is_known_by_its_host_issuer_and_serial`.
- [`crates/fleet-server/src/trust/bootstrap.rs`](../../crates/fleet-server/src/trust/bootstrap.rs):
  `a_failed_entry_keeps_no_pkcs12_file`,
  `every_certificate_keeps_a_pkcs12_file_until_it_ends_or_is_forgotten`,
  `no_debug_shows_a_password_or_a_key` and `without_the_key_nothing_is_issued`.
- [`crates/fleet-server/src/trust/ca.rs`](../../crates/fleet-server/src/trust/ca.rs):
  `a_bootstrap_ca_key_must_be_its_own_and_its_certificates`,
  `a_bootstrap_certificate_is_a_client_leaf_of_the_named_subject`,
  `a_bootstrap_subject_is_carried_only_when_well_formed` and
  `a_password_seals_the_key_with_its_certificate`.
- [`crates/fleet-server/src/trust/enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs):
  `an_approval_carries_the_bootstrap_values_or_signs_nothing` and
  `the_default_share_is_a_quarter_of_the_queue`.
- [`crates/fleet-server-ha/tests/instances.rs`](../../crates/fleet-server-ha/tests/instances.rs):
  `an_enrolment_approved_on_one_instance_is_handed_out_by_the_other` and
  `the_bound_of_the_enrolment_queue_counts_the_requests_of_every_instance`.
- [`crates/fleet-server/tests/mutual_tls.rs`](../../crates/fleet-server/tests/mutual_tls.rs):
  `a_renewal_by_its_proof_carries_the_proven_certificates_values`,
  `an_issued_bootstrap_certificate_enrols_is_listed_and_revoked_by_its_serial` and
  `issuing_needs_the_key_and_a_request_within_bounds`.
- [`crates/fleet-server/tests/rest_api.rs`](../../crates/fleet-server/tests/rest_api.rs):
  `the_ui_and_the_enrolment_api_share_their_names` and
  `the_ui_asks_for_a_bootstrap_password_of_8_to_128_characters`.
-
  [`crates/fleet-protocol/src/identity/pkcs12.rs`](../../crates/fleet-protocol/src/identity/pkcs12.rs):
  `a_bootstrap_file_opens_under_its_password_alone`.
- [`crates/hivevm-nofollow/src/password.rs`](../../crates/hivevm-nofollow/src/password.rs):
  `a_password_file_gives_its_first_line_and_refuses_the_rest`.

`one_bootstrap_certificate_holds_at_most_its_share` in
[`enrolment.rs`](../../crates/fleet-server/src/trust/enrolment.rs) also carries `Verifies: Q-2`. It
bounds the share of the queue one bootstrap certificate holds (clause 14).

Tests that carry `Verifies: SEC-enrolment-bootstrap-or-token` decide:

- during a window, a Server with `token_listen` files the CSR of a valid token under the token
  (clauses 9, 12, 15);
- the approval of that CSR signs it with the token's subject values (clause 15);
- the enrolment listener asks for no client certificate and serves no path but `/v1/opamp`
  (clause 9);
- the Server answers `401` to a missing token, a wrong secret, or an unknown id (clause 12);
- the Server answers `401` to an ended token, a deleted token, or one past `max_hosts`
  (clause 12);
- outside a window the Server answers `503` (clause 12);
- a refused token counts in the admission throttle (clause 12);
- the token list never holds a secret, and the store holds only its hash (clauses 10, 11, 13);
- `validity_days`, `max_hosts` and the subject outside their bounds are answered `400`
  (clause 11);
- `token_listen` equal to another plane's address, or without `[client_ca]`, fails startup naming
  the key (clause 9);
- a Client with `token_file` enrols and reconnects with its issued certificate (clause 31);
- that Client then deletes the token file (clause 31);
- a Client with both a token and a bootstrap pair fails startup (clause 31);
- on Windows, a token file open to anyone beyond the Client's account, SYSTEM and the
  Administrators is refused naming whom, and one granted to the Client's account by an alias is
  kept (`a_token_file_open_beyond_the_clients_keepers_is_refused_naming_whom`,
  `a_token_file_granted_to_the_clients_account_by_alias_is_kept`, clause 31);
- two instances on PostgreSQL never file more keys for one token than `max_hosts` (clause 13);
- a fuzz target reads the enrolment listener's request head (clause 12):
  `fuzz/fuzz_targets/enrolment_token_header.rs`.

Tests that carry `Verifies: SEC-enrolment-bootstrap-or-token, Q-7`:

- in `crates/fleet-server/src/config.rs`, that a `server.toml` with `[client_ca] validity_days = 91`
  fails the load, naming `[client_ca] validity_days` and 90, and that one with 90 loads
  (clause 19);
- in `crates/fleet-server/src/config.rs`, in the test build, which carries `post-quantum`, that the
  same holds for a `[client_ca]` that names its ML-DSA pair (clauses 19, 20);
- in `crates/fleet-server/src/trust/ca.rs`, that a client CA built from a `[client_ca]` with
  `validity_days = 90` issues a classical client certificate that ends 90 days after it is issued
  (clauses 19, 21);
- in `crates/fleet-server/src/trust/ca.rs`, in the test build, which carries `post-quantum`, that
  the same holds for an ML-DSA-65 client certificate (clauses 20, 21);
- in `crates/fleet-server/src/config.rs`,
  `the_client_certificate_bound_is_its_own_constant_and_the_upgrade_names_it`: the bound is a
  constant written out that cites Q-7 and takes nothing from the bootstrap certificate's cap, and
  the upgrade page of the manual and the changelog name `validity_days` and the fix (clauses 22,
  23).

**Not mechanically decidable:** review holds the following (clauses 6, 7 and 8):

- the UI never stores a typed password;
- the Server never puts the server CA into a PKCS#12 file;
- the tab offers **Delete** only on revoked rows and asks before it deletes.

Review of `packaging/linux/postinst` holds that the post-install of the `.deb` and `.rpm` enrols
nothing (clause 30).

**Not mechanically decidable:** that no log line or audit entry carries a token's secret
(clause 10). The review checks every log and audit call on the paths that hold one.
