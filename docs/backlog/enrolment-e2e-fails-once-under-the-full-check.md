# A test of enrolment_e2e finds the proxy credential in the Client's state, now and then

**Kind:** defect. It may be a leak of the proxy password to disk, so it is more than a flaky test.

**Observed.**

- On 2026-12-09 the pre-push hook's `scripts/check-all.sh` on branch `adr/collector-second-oracle`
  (head e2fc35721, which does not touch the file) failed in
  `crates/fleet-agent/tests/enrolment_e2e.rs`: "test result: FAILED. 13 passed; 1 failed; …
  finished in 15.81s". The output was `cargo test`'s, not nextest's. The failing test's name and
  message were not kept. The file alone then passed under nextest and under `cargo test -p
  fleet-agent --no-default-features`, 14 of 14 each.
- Later the same day, on branch `perf/faster-checks` (head 1df1c4c17, which touches no Rust code),
  `cargo test -p fleet-agent --locked --no-default-features` failed in the same file, 13 passed and
  1 failed, in 30.36 s. The test was
  `a_client_with_basic_reaches_its_server_through_the_proxy_on_both_transports`, at
  `enrolment_e2e.rs:183`, with the message
  "https: /tmp/.tmp6MCeMn/client-state/connection-settings.pb holds the credential". So on the
  first of its two transports, the file of the Client's connection settings held the proxy
  password `pr0xy-pw-e2e` or the start of its Basic value `ZmxlZXQ6`. The test reads every file
  under the Client's directory for both strings.

Both failures came under `cargo test`, where the file's 14 tests run as threads of one process.

**Where.** Not known. `crates/fleet-agent/src/connection.rs` writes `connection-settings.pb` from a
Server's offer, and drops an offered `proxy`, `tls` and `headers` before it stores the rest.
Questions to answer first:

- Which of the two strings the file held, and in which field. A chance match is not plausible for
  eight or twelve given bytes.
- Whether another test of the same process puts the credential where this Client reads it: an
  environment variable, a shared directory, or a Server that offers it.
- Whether the Client can store it on its own, in a path the threads make likely.

A loop of `cargo test -p fleet-agent --test enrolment_e2e` under load, with the file kept on a
failure, should show the content. Until it is explained, the test must not be retried until green
([`AGENTS.md` §5](../../AGENTS.md#5-quality-bar--definition-of-done)).
