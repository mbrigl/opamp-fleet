# One test of enrolment_e2e failed once under the full check, unnamed

**Kind:** defect.

**Observed.** On 2026-12-09 the pre-push hook's `scripts/check-all.sh` on branch
`adr/collector-second-oracle` (head e2fc35721, which does not touch the file) failed in
`crates/fleet-agent/tests/enrolment_e2e.rs`: "test result: FAILED. 13 passed; 1 failed; …
finished in 15.81s". The output was `cargo test`'s, not nextest's, so it came from the pass of
`scripts/check-rust.sh` that runs, in a scope, each test reading the tree with `cargo test
--workspace --test <name>`. The failing test's name and message were not kept: only the last
lines of the hook's output were. The file alone then passed under nextest and under `cargo test
-p fleet-agent --no-default-features`, 14 of 14 each, and a full `scripts/check-rust.sh` run
with its whole log passed too, the file finishing in 15.82s.

**Where.** Not known. Since the failing run took as long as the passing ones, no test waited out
its deadline; one failed early or at the end. Under `cargo test` the file's 14 tests run as
threads of one process, each with its own Server and Client, while nextest runs them as separate
processes; something shared within the process, a port, an environment variable or a file under
a common directory, is the first thing to suspect. Several deadlines are 10 s (`past`,
`an_enrolment_needs_no_heartbeat`) where the others are 20 s, which the load of the full check
may also reach. The next failure should be caught with its whole output before it is chased:
the hook's log, or a loop of `cargo test -p fleet-agent --test enrolment_e2e` under load.
