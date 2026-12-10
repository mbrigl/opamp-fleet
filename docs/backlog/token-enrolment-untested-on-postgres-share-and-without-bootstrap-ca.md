# Enrolment by token is untested for the queue share on PostgreSQL and in a fleet without a bootstrap CA

**Kind:** doubt.

**Observed.** On 2026-12-10 the design revision of the spec `enrolment-by-token` found two paths of
[SEC-enrolment-by-token](../adr/SEC-enrolment-by-token.md) that no test drives. Each path has held
a defect before:

- **The share of a token on PostgreSQL.** `max_pending_per_bootstrap` bounds the requests of one
  token as of one bootstrap certificate (SEC-enrolment-by-token §5). The review of ticket 01 found
  that the PostgreSQL store counted no request by token toward that share (its item 4, fixed as
  T10 of ticket 03 in the hand-off of #287). The fix added
  `OR request -> 'requester' ->> 'token' = $2` to the count, with no test. The store's contract
  `acts`, which runs on both stores, files requests by bootstrap certificate alone. The test
  `a_token_holds_its_share_of_the_queue_and_a_key_past_it_counts_nothing` in
  `tests/mutual_tls.rs` runs on the filesystem store. So dropping the clause again turns no test
  red.
- **A fleet that enrols by token alone.** Since 7141e092c an `[enrolment]` may name
  `token_listen` without `bootstrap_ca_file`
  ([SEC-admission-bootstrap-ca-optional §17](../adr/SEC-admission-bootstrap-ca-optional.md)). The
  Server tests with `tokens_alone` check the handshake, the `409` on a bootstrap certificate's
  issue, and a certificate below an intermediate. No test files a token's request there, approves
  it, and admits the issued certificate on the Agent plane. The Client's token tests in
  `crates/fleet-agent/tests/enrolment_e2e.rs` start a Server that also sets a bootstrap CA
  (`enrolling::Server::start_with_tokens`). The same commit fixed a defect on exactly this
  configuration: `Issuers::classify` admitted a certificate below an intermediate of the client CA
  as a member's whenever no bootstrap CA was set.

**Where.** `crates/fleet-server/src/postgres/enrolment.rs` (the share count in `take`, the contract
`acts`); `crates/fleet-server/tests/mutual_tls.rs` (`Setup::tokens_alone`);
`crates/fleet-agent/tests/enrolling/mod.rs` and `crates/fleet-agent/tests/enrolment_e2e.rs`.

**Idea.** Add a request by token to the contract `acts`, so both stores hold the share by token.
Add one end-to-end test in which a Client enrols by token against a Server without a bootstrap CA
and then connects with its issued certificate.
