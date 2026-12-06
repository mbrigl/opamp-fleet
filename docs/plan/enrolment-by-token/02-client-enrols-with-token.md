# Ticket: A Client enrols with a token file and then connects with its own certificate

## What to build

The tracer bullet's other end. `supervisor.toml` gains `[enrolment]` with `token_file` and
`endpoint`. With `token_file` set, `[tls] cert_file` and `key_file` are no longer required. The
Client makes its key, sends its CSR with the token to the enrolment endpoint, waits for the
approval, takes the certificate offered, and reconnects to its `endpoint` with it. Once it has
connected, it deletes the token file. The manual's Client pages describe the new way in.

## Acceptance criteria

- [ ] Given a Server with `token_listen` and a Client whose `supervisor.toml` names a token file and
      the enrolment endpoint, when the operator approves the request, then the Client connects to
      the Agent plane with its issued certificate and its Agents appear in the fleet.
- [ ] Given that Client after its first connection with the issued certificate, when the test looks
      at the token file, then it is gone; a file the Client cannot delete leaves a warning naming
      it.
- [ ] Given a `supervisor.toml` that names both a token file and a bootstrap pair, when the Client
      starts, then it fails, naming the keys.
- [ ] Given a token file larger than 256 bytes, owned by another account, or readable by others,
      when the Client starts, then it fails, naming the file.
- [ ] Given a `ws://` or `http://` enrolment endpoint off the loopback, when the Client starts, then
      it fails, naming `[enrolment] endpoint`.
- [ ] Given the enrolment by bootstrap certificate, when its end-to-end tests run, then they pass
      unchanged.

## Read first

- Touches: `crates/fleet-agent/src/config.rs`, `crates/fleet-agent/src/service/enrol.rs`,
  `crates/fleet-agent/src/csr.rs`, `crates/fleet-agent/src/tls.rs`,
  `crates/fleet-agent/src/connection.rs`, `crates/fleet-agent/tests/enrolment_e2e.rs`,
  `docs/manual/client-connection.md`, `docs/manual/client-config-reference.md`,
  `docs/manual/client-identity.md`.
- The record: [SEC-enrolment-by-token §6](../../adr/SEC-enrolment-by-token.md);
  [SEC-bootstrap-certificates-and-enrolment §15](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §16](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §17](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §18](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  SEC-connection-settings-never-plaintext; SEC-secrets-wiped-client-copies-locked for the
  token in memory.
- Glossary: Enrolment token, Enrolment, Host.
- Golden path: how the Client reads `bootstrap.p12`, enrols, and drops the bootstrap identity
  afterwards.
- Seam: the Client's enrolment end-to-end tests with a real Server.

## Blocked by

- docs/plan/enrolment-by-token/01-server-admits-token-request.md

## Mode

with the human: it decides where a secret lives on the host and when it is deleted.
