# Ticket: The UI issues tokens, `service install` takes one, and the manual tells the whole way

## What to build

The operator-facing finish. The Enrolments tab issues a token with the six subject fields, the end
and `max_hosts`, shows it once with a copy button, lists and deletes tokens, and shows a pending
request's token. `service install` gains `--enrolment-token-file` and `--enrolment-endpoint`, and
the questionnaire offers the token beside the bootstrap pair. The manual's setup, lifecycle, Server
and Client pages describe enrolment by token end to end, and the changelog names the new keys.

## Acceptance criteria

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

- docs/plan/enrolment-by-token/02-client-enrols-with-token.md
- docs/plan/enrolment-by-token/03-token-lifecycle-and-bounds.md

## Mode

with the human: the operator's words and screens are the human's to judge.
