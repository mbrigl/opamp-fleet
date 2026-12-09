# The self-update tests run one at a time

**Kind:** idea. Moderate gain, with a risk of flaky deadlines; not a quick change.

**Observed.** On 2026-12-09, after the tests began to reuse a newer Client built from the same
commit, the ten tests of `crates/fleet-agent/tests/self_update_e2e.rs` that cargo-nextest selects
took 124 s on a new commit and 103 s on a repeated run that built nothing. They take the lock file
`self-update-e2e.lock` one at a time. So their time is the sum of their own waits on restarts and
rollback deadlines; the longest test alone takes about 70 s. The file's comment gives the reason
for the lock: the build of a newer Client starved the deadlines of the other tests on a small
runner.

They still build the newer Client a second time, once per commit and version, in a target
directory of their own: on a new commit that took about 20 s of the 124 s.

**Idea.** Build the three Clients first, behind the lock of the build, before any test starts a
Client. Then let the tests run side by side, or in a nextest group of a few threads. The chain
would shrink to about the longest test.

**Where.** `self_update_e2e.rs` (its lock) and `tests/self_updating/mod.rs`, perhaps the serial
group of `.config/nextest.toml`
([DEV-tests-run-by-nextest](../adr/DEV-tests-run-by-nextest.md)).

**Not verified.** Whether the deadlines hold when the tests run side by side under the load of a
full check and on a small CI runner. A flaky deadline must not be retried until green.
