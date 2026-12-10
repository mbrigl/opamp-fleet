# Ticket: A token's share of the queue holds on both stores, and a fleet without a bootstrap CA enrols by token end to end

From the backlog entry `token-enrolment-untested-on-postgres-share-and-without-bootstrap-ca.md`,
which this ticket's branch deletes. The human ordered it on 2026-12-10.

## What to build

Two tests for paths of SEC-enrolment-by-token that no test drives, each of which has held a defect
before, and whatever fix they show is needed:

- The enrolment store's contract, which runs on the filesystem and the PostgreSQL store, files
  requests by token as well as by bootstrap certificate, so both stores hold a token's share of
  `max_pending_per_bootstrap` (SEC-enrolment-by-token §5).
- One end-to-end run in which a Client enrols by token against a Server whose `[enrolment]` names
  `token_listen` and no `bootstrap_ca_file` (SEC-admission-bootstrap-ca-optional §17), an
  operator approves, and the Client then connects on the Agent plane with its issued certificate.

## Acceptance criteria

- [ ] Given a store with `max_pending_per_bootstrap = 2` and two pending requests of one token,
  when a third request of that token is taken, then it is refused as beyond the share, on the
  filesystem store and on the PostgreSQL store alike; and a request of another token is taken.
- [ ] Given the PostgreSQL count without the token clause (the fix of #287 reverted), when the
  contract runs, then the share test fails.
- [ ] Given a Server with `token_listen` and no `bootstrap_ca_file`, when a Client enrols with a
  token and an operator approves, then the Client holds a certificate of the client CA and its
  next connection on the Agent plane is admitted as a member.
- [ ] Given the same Server, when the Client's enrolment is rejected, then the Client holds no
  certificate and the Agent plane refuses it.

## Read first

- Touches: `crates/fleet-server/src/postgres/enrolment.rs`, the enrolment store contract and its
  filesystem twin under `crates/fleet-server/src/`, `crates/fleet-server/tests/mutual_tls.rs`
  (`Setup::tokens_alone`), `crates/fleet-agent/tests/enrolling/mod.rs`,
  `crates/fleet-agent/tests/enrolment_e2e.rs`.
- The backlog entry above, and the review item 4 of ticket 01 of `enrolment-by-token` in the
  hand-off of #287.
- Golden path: the token tests of `enrolment_e2e.rs` (`enrolling::Server::start_with_tokens`) and
  `a_token_holds_its_share_of_the_queue_and_a_key_past_it_counts_nothing` in `mutual_tls.rs`.
- The PostgreSQL store runs against the host's PostgreSQL (`FLEET_TEST_POSTGRES_*`).

## Blocked by

- None (can start immediately)

## Mode

unattended. The criteria are decidable by tests, no decision of the human is open, and the change is
tests plus at most a fix the tests show. Stop: a fix that changes what SEC-enrolment-by-token or
SEC-admission-bootstrap-ca-optional decides, or a third failed attempt at the same test, hands off
with the state written here.
