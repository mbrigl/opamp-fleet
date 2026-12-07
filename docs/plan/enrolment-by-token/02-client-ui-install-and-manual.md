# Ticket: A Client enrols with a token file, the UI issues tokens, `service install` takes one, and the manual tells the whole way

## What to build

This ticket folds two slices into one session, at the human's request (2026-12-06), to save a
review and its checks.

### A Client enrols with a token file and then connects with its own certificate

The tracer bullet's other end. `supervisor.toml` gains `[enrolment]` with `token_file` and
`endpoint`. With `token_file` set, `[tls] cert_file` and `key_file` are no longer required. The
Client makes its key, sends its CSR with the token to the enrolment endpoint, waits for the
approval, takes the certificate offered, and reconnects to its `endpoint` with it. Once it has
connected, it deletes the token file. The manual's Client pages describe the new way in.

### The UI issues tokens, `service install` takes one, and the manual tells the whole way

The operator-facing finish. The Enrolments tab issues a token with the six subject fields, the end
and `max_hosts`, shows it once with a copy button, lists and deletes tokens, and shows a pending
request's token. `service install` gains `--enrolment-token-file` and `--enrolment-endpoint`, and
the questionnaire offers the token beside the bootstrap pair. The manual's setup, lifecycle, Server
and Client pages describe enrolment by token end to end, and the changelog names the new keys.

## Acceptance criteria

### A Client enrols with a token file and then connects with its own certificate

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

### The UI issues tokens, `service install` takes one, and the manual tells the whole way

- [ ] Given the Enrolments tab, when the operator issues a token, then it is shown once and never
      again, and the list shows the new token without its secret.
- [ ] Given a pending request by token, when the tab lists it, then it names the token's id and
      subject.
- [ ] Given `service install --enrolment-token-file <path> --enrolment-endpoint <URL>` on a fresh
      host, when it runs, then `supervisor.toml` names the token and the endpoint, the token lies in
      the state directory readable by the Client's account alone, and the service enrols with it.
- [ ] Given the questionnaire, when the operator chooses a token, then it asks for the token file
      and the enrolment endpoint and not for a bootstrap pair.
- [ ] Given the manual, when `scripts/check-manual.sh` runs, then it passes, and the setup and
      lifecycle pages describe issuing a token, installing with it and approving the host.

## Read first

### A Client enrols with a token file and then connects with its own certificate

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

### The UI issues tokens, `service install` takes one, and the manual tells the whole way

- Touches: `crates/fleet-server/static/index.html`, `crates/fleet-agent/src/cli.rs`,
  `crates/fleet-agent/src/config_init.rs`, `crates/fleet-agent/src/main.rs`,
  `docs/manual/setup.md`, `docs/manual/lifecycle.md`, `docs/manual/server.md`,
  `docs/manual/client-install.md`, `docs/manual/client-identity.md`, `CHANGELOG.md`.
- The record: [SEC-enrolment-by-token §3](../../adr/SEC-enrolment-by-token.md),
  [SEC-enrolment-by-token §6](../../adr/SEC-enrolment-by-token.md);
  [SEC-bootstrap-certificates-and-enrolment §8](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §16](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §17](../../adr/SEC-bootstrap-certificates-and-enrolment.md),
  [SEC-bootstrap-certificates-and-enrolment §18](../../adr/SEC-bootstrap-certificates-and-enrolment.md);
  SRV-ui-colours-with-shiki for the tab.
- Golden path: the tab's bootstrap-certificate form and list; how `service install --endpoint` finds
  the bootstrap identity beside the program or in `--fleet-files`.
- Seam: the UI tests the Server already runs against `index.html`; the install tests of the Client.

## Blocked by

- docs/plan/enrolment-by-token/01-server-admits-token-request.md
- docs/plan/enrolment-by-token/03-token-lifecycle-bounds-and-postgresql.md

## Mode

with the human: it decides where a secret lives on the host and when it is deleted, and the
operator's words and screens are the human's to judge.
