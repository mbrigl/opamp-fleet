# Ticket: The Server files a token's certificate request from its enrolment listener

## What to build

The tracer bullet, Server side. `server.toml` gains `[enrolment] token_listen`. An instance that
opens the Agent plane opens the enrolment listener beside it: TLS 1.3 with the Agent plane's
server certificate, no client certificate asked, `/v1/opamp` alone. `POST
/api/v1/enrolment-tokens` issues a token, shown once, and the filesystem store keeps its id, the
hash of its secret, its subject values, its end and `max_hosts`. A request on the enrolment
listener with `Authorization: Bearer <token>` during an open window files its CSR in the pending
queue under the token. An operator's approval signs it with the token's subject values, and the
Server offers the certificate on that connection. Listing, deleting, the bounds of the fields and
the throttle wait for ticket 03. The Client waits for ticket 02.

## Acceptance criteria

- [ ] Given a Server with `token_listen` and a token issued through the REST API, when a test
      client sends a CSR with that token to the enrolment listener during a window, then the queue
      lists the request with the token's id and the key's fingerprint.
- [ ] Given that pending request, when the operator approves it, then the Server signs a
      certificate with the token's subject values and offers it on that connection.
- [ ] Given that request without a token, with a wrong secret or an unknown id, when it reaches the
      listener, then the Server answers `401` and files nothing.
- [ ] Given no open window, when a request with a valid token arrives, then the Server answers
      `503`.
- [ ] Given the enrolment listener, when a peer presents a client certificate or asks for any path
      but `/v1/opamp`, then the certificate is not asked for or used, and the path answers `404`.
- [ ] Given the Agent plane, when a peer connects without a client certificate, then the handshake
      fails, as the mutual-TLS tests already pin.
- [ ] Given `token_listen` equal to the Agent plane's or the Operator plane's address, or without
      `[client_ca]`, when the Server starts, then it fails, naming `[enrolment] token_listen`.
- [ ] Given the token store on disk, when it is read, then it holds the hash of the secret and
      never the secret, and no log line holds the secret.

## Read first

- Touches: `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/instance.rs`,
  `crates/fleet-server/src/main.rs`, `crates/fleet-server/src/transport.rs`,
  `crates/fleet-server/src/agent_cases.rs`, `crates/fleet-server/src/enrolment.rs`,
  `crates/fleet-server/src/fs/enrolment.rs`, a new `crates/fleet-server/src/enrolment_token.rs`
  and its filesystem adapter, `crates/fleet-server/src/api.rs`,
  `crates/fleet-server/src/operator_cases.rs`, `crates/fleet-server/src/audit.rs`,
  `crates/fleet-server/tests/mutual_tls.rs`, `crates/fleet-server/tests/rest_api.rs`.
- The record: [SEC-enrolment-by-token §1](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §2](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §4](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §5](../../adr/SEC-enrolment-by-token.md);
  [SEC-bootstrap-certificates-and-enrolment §9](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §10](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §11](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  [SEC-admission-by-client-certificate §5](../../adr/SEC-admission-by-client-certificate.md),
  [SEC-admission-by-client-certificate §17](../../adr/SEC-admission-by-client-certificate.md);
  SRV-instance-opens-chosen-planes.
- Glossary: Enrolment token, Enrolment, Bootstrap certificate, Agent plane, Operator plane.
- Golden path: how an enrolment connection by bootstrap certificate is told apart, admitted and
  filed today, and how a bootstrap certificate is issued and recorded.
- Seam: the Server's integration tests through its listeners and REST API.

## Blocked by

- None (can start immediately)

## Mode

with the human. It starts only once the human has reviewed SEC-enrolment-by-token. It builds the
first listener that admits a peer without a certificate, and the human reviews its admission before
more is built on it.
