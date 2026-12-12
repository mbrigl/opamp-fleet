# SEC-enrolment-by-token: Enrolment by a token on a listener of its own, still approved by an operator

- **Status:** 🟢 accepted
- **Date:** 2026-12-10
- **Deciders:** Markus Brigl
- **Applies to:** the enrolment listener and its admission in `crates/fleet-server/src/agent_plane/transport.rs` and `crates/fleet-server/src/agent_plane/agent_cases.rs`, the enrolment tokens in a new `crates/fleet-server/src/trust/enrolment_token.rs` with their filesystem and PostgreSQL adapters, the requester of a pending request in `crates/fleet-server/src/trust/enrolment.rs`, the `/api/v1/enrolment-tokens` routes in `crates/fleet-server/src/operator_plane/api/enrolment.rs` and `crates/fleet-server/src/operator_plane/operator_cases.rs`, the `[enrolment]` section of `server.toml` in `crates/fleet-server/src/trust/sections.rs`, the `[enrolment]` section of `supervisor.toml` and its parsing in `crates/fleet-agent/src/config/mod.rs`, the enrolment in `crates/fleet-agent/src/service/enrol.rs`, `service install` and its questionnaire in `crates/fleet-agent/src/cli.rs` and `crates/fleet-agent/src/config/init.rs`, the Enrolments tab in `crates/fleet-server/static/index.html`, and every document that tells an operator how to issue, hand out or delete an enrolment token or how a host enrols with one

## Context

A host enrols today with a bootstrap certificate
([SEC-bootstrap-certificates-and-enrolment](SEC-bootstrap-certificates-and-enrolment.md)). The
host presents it in the handshake of the Agent plane. The Server tells the enrolment connection
apart by the bootstrap CA, files its CSR in the pending queue, and an operator approves it.

Automation finds the bootstrap certificate awkward. A provisioning tool such as cloud-init, an
MDM or Ansible has to deliver a PKCS#12 file and its password to each host. A string in one file
is what such tools pass most easily. Other systems enrol by such a string: Kubernetes' kubelet TLS
bootstrap, Elastic Fleet's enrolment tokens, SPIRE's join tokens.

[SEC-admission-bootstrap-ca-optional](SEC-admission-bootstrap-ca-optional.md) considered *a
bootstrap token in a header instead of a bootstrap certificate* and rejected it. A listener has one
client-certificate rule. A token in HTTP would make the Agent plane's certificate optional, or
need a third listener. The human now chooses the third listener, so the Agent plane keeps
`ClientAuth::Required` without an exception. The specification is changed to allow it: the Threats
section names the enrolment listener as the one place a peer reaches the Server without a client
certificate, and only to send a certificate request.

Forces:

- **The approval stays.** The human requires that an operator approves every host, as today. A
  token is permission to ask, never admission. An intercepted token therefore files a request the
  operator sees with its key's fingerprint, and enrols nothing unseen.
- **A token is a secret that travels.** It crosses the network on every enrolment request and can
  reach a proxy or a log on the way. So it opens as little as possible, ends early, and is stored on
  the Server only as a hash.
- **The key stays on the host.** The Client makes the key and sends a CSR, as with a bootstrap
  certificate. With a token the Server makes no key at all.
- **Q-2 bounds every input and queue.** A listener open to peers without a certificate is the
  first place an unauthenticated peer reaches. It reads the token before anything else, and the
  admission throttle counts every refused token.
- **One token serves a rollout.** The human chooses a token for several hosts, with an end and a
  bounded number of hosts, as a bootstrap certificate serves several hosts today.
- **Both ways stay.** The human keeps the bootstrap certificate beside the token.
- **A Gateway comes later.** The human leaves enrolment by token through a Gateway out. A Gateway
  admits no peer without a certificate.

## Decision

We will let a host ask for enrolment by an enrolment token on a listener of its own, without a
client certificate, and sign its CSR only on an operator's approval.

1. **The enrolment listener.**
   - `[enrolment] token_listen` in `server.toml` names its address. Without the key the Server
     opens no enrolment listener and accepts no token.
   - The key needs `[enrolment]` and `[client_ca]`. An address equal to the Agent plane's or the
     Operator plane's fails startup, naming the key.
   - An `[enrolment]` with `token_listen` needs no `bootstrap_ca_file`
     ([SEC-admission-bootstrap-ca-optional §17](SEC-admission-bootstrap-ca-optional.md)).
   - An instance opens the listener exactly when it opens the Agent plane
     ([SRV-peer-is-host-or-certificate](SRV-peer-is-host-or-certificate.md)). It opens no plane
     of its own.
   - The listener serves TLS 1.3 with the Agent plane's server certificate and key (`[tls]`). Its
     handshake asks for no client certificate.
   - It serves `/v1/opamp` over WebSocket and plain HTTP, and nothing else. Every other path answers
     `404`.
2. **An enrolment token.**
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
3. **The Operator plane issues, lists and deletes tokens.**
   - `POST /api/v1/enrolment-tokens` takes `{"subject": {…}, "validity_days": n, "max_hosts": m}`.
   - `subject` follows the six attributes of
     [SEC-bootstrap-certificates-and-enrolment §1](SEC-bootstrap-certificates-and-enrolment.md).
     The Server refuses the request `400` as that clause does.
   - `validity_days` is 1 to 90 and defaults to 10. `max_hosts` is 1 to 1024 and defaults to 1. The
     Server answers any other value `400`, naming the field.
   - The Server answers `201` with `id`, `token`, `subject`, `not_after_ms` and `max_hosts`.
   - `GET /api/v1/enrolment-tokens` lists every token with its id, subject, end, `max_hosts` and the
     number of keys it has filed. It never lists a secret.
   - `DELETE /api/v1/enrolment-tokens/{id}` deletes a token at once. Requests it has filed stay in
     the queue for the operator to decide.
   - The Server audits `enrolment.token_issued` and `enrolment.token_deleted` with the token's id.
   - The routes are cross-site protected, as every changing route of the plane is.
4. **The listener admits a token, and nothing else.**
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
5. **An admitted request is an enrolment request like any other.**
   - From the admission on,
     [SEC-bootstrap-certificates-and-enrolment §9](SEC-bootstrap-certificates-and-enrolment.md),
     [SEC-bootstrap-certificates-and-enrolment §10](SEC-bootstrap-certificates-and-enrolment.md),
     [SEC-bootstrap-certificates-and-enrolment §11](SEC-bootstrap-certificates-and-enrolment.md)
     hold as for an enrolment connection. The Server reads only a CSR, files it under its key,
     and an operator approves or rejects it.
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
6. **The Client enrols with a token from a file.**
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
   - The install does not enrol. The service enrols once the operator starts it.
   - `service uninstall` deletes the copy.
7. **The token records live with the other enrolment records.**
   - With the filesystem store the Server keeps them in `data_dir/enrolment-tokens.json`, readable
     by the Server's account alone.
   - With PostgreSQL it keeps them in a table of their own, so every instance admits the same tokens
     ([SRV-state-stores-contract-pair](SRV-state-stores-contract-pair.md)).
   - Counting a filed key and checking `max_hosts` is one atomic step on either store.

**Out of scope:**

- enrolment by token through a Gateway; a Gateway still admits no peer without a certificate;
- a token for a single host that replaces the approval;
- retiring the bootstrap certificate;
- the operator's own credential on the Operator plane.

## Latitude

None.

## Alternatives considered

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
  that delivers `bootstrap.p12` today. The human keeps both.
- **A token with a password hash such as Argon2.** It slows a guess of a low-entropy secret. A
  secret of 32 random bytes cannot be guessed, so SHA-256 is enough, and the listener does not pay
  for a slow hash on every refused request.
- **A token the Server can show again.** It would need the secret in clear or encrypted on the
  Server. The operator issues a new one instead.

## Sources / Prior art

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
- All five pages were fetched on 2026-12-06 and say what is written above.

## Consequences

- Positive: a provisioning tool enrols a host by writing one string to a file.
- Positive: the Server makes no key for an enrolment by token.
- Positive: the Agent plane keeps one rule, a client certificate in every handshake.
- Positive: every host still waits for an operator's approval, and an intercepted token shows up in
  the queue with its key's fingerprint.
- Negative / trade-offs: a third listener and port, its TLS and its firewall rule.
- Negative / trade-offs: the first listener on which a peer without a certificate reaches the
  Server. Q-2 asks for its bounds and a fuzz target for the header.
- Negative / trade-offs: a token can reach a proxy or a log on its way. It serves a bounded number
  of hosts and ends within 90 days, but until it ends, a copy fills the queue with requests the
  operator has to reject.
- Negative / trade-offs: two ways in to test and document.
- Follow-ups: enrolment by token through a Gateway; whether the bootstrap certificate retires once
  tokens serve every rollout.

## Enforcement

Tests that cite this ADR with a `Verifies:` marker:

- during a window, a Server with `token_listen` files the CSR of a valid token under the token
  (clauses 1, 4, 5);
- the approval of that CSR signs it with the token's subject values (clause 5);
- the enrolment listener asks for no client certificate and serves no path but `/v1/opamp`
  (clause 1);
- the Server answers `401` to a missing token, a wrong secret, or an unknown id (clause 4);
- the Server answers `401` to an ended token, a deleted token, or one past `max_hosts` (clause 4);
- outside a window the Server answers `503` (clause 4);
- a refused token counts in the admission throttle (clause 4);
- the token list never holds a secret, and the store holds only its hash (clauses 2, 3, 7);
- `validity_days`, `max_hosts` and the subject outside their bounds are answered `400` (clause 3);
- `token_listen` equal to another plane's address, or without `[client_ca]`, fails startup naming
  the key (clause 1);
- a Client with `token_file` enrols and reconnects with its issued certificate (clause 6);
- that Client then deletes the token file (clause 6);
- a Client with both a token and a bootstrap pair fails startup (clause 6);
- on Windows, a token file open to anyone beyond the Client's account, SYSTEM and the
  Administrators is refused naming whom, and one granted to the Client's account by an alias is
  kept (`a_token_file_open_beyond_the_clients_keepers_is_refused_naming_whom`,
  `a_token_file_granted_to_the_clients_account_by_alias_is_kept`, clause 6);
- two instances on PostgreSQL never file more keys for one token than `max_hosts` (clause 7);
- a fuzz target reads the enrolment listener's request head (clause 4).

**Not mechanically decidable:** that no log line or audit entry carries a token's secret (clause 2).
The review checks every log and audit call on the paths that hold one.
