# CLT-log-level-raised-remotely: The Server raises a Client's log level for a bounded time

- **Status:** 🟢 accepted
- **Date:** 2026-11-29
- **Deciders:** Markus Brigl
- **Applies to:** the log filter in `crates/fleet-agent/src/main.rs` and `crates/fleet-agent/src/observability/logging.rs`, the remote configuration of the Client Agent in `crates/fleet-agent/src/reconfigure.rs`, the `[logging] remote_level_secs` key and its check in `crates/fleet-agent/src/config/mod.rs`, and every document that tells an operator how to raise a Client's log level

## Context

The Client logs at the level the environment names, `info` by default. The file has no level key
([CLT-installed-service-capped-log §20](CLT-installed-service-capped-log.md)). To see more, a
person on the host changes the service's environment and restarts it. On a fleet of hosts nobody
logs in to, a fault that needs `debug` stays unexplained.

The Client Agent already takes a remote configuration: the Server's set of `[[supervisor]]`
blocks, stated for the Agent type `supervisor`
([CLT-server-manages-set-and-logging §1](CLT-server-manages-set-and-logging.md)). An operator
states a Configuration there with the means the Server has. A table beside the blocks reaches the
Client without a protocol extension. The Client reads `[logging]` there
([CLT-server-manages-set-and-logging](CLT-server-manages-set-and-logging.md)), and this record
decides what it does with it.

A raised level fills a disk when someone forgets it. The human chose a level that falls back by
itself after a configurable time.

## Decision

We will let the Client Agent's remote configuration raise the Client's log level until a time
runs out.

1. **An offered entry may carry `[logging] level`.**
   - The value is one of `error`, `warn`, `info`, `debug` and `trace`.
   - Every other key of `[logging]` in an offer is ignored.
   - An offer with an unknown value, or with a level in more than one entry, fails. It is reported
     `FAILED` with the reason before anything stops.
2. **An applied level holds for `[logging] remote_level_secs`.**
   - The key is in the Client's file. The default is 3 600 seconds.
   - The Client must refuse `0` when it loads its configuration.
   - The level applies to the log file and to standard error alike.
3. **The level falls back to the start level.**
   - The start level is the one the process started with.
   - It returns when the time runs out, when a later offer carries no level, or when the process
     ends.
   - The Client logs each change of the level at `info`, with the level and the time left.
4. **Nothing restores a level at start.**
   - A stored offer read at start raises nothing.
   - An offer of the hash applying or applied is a report
     ([CLT-server-manages-set-and-logging §28](CLT-server-manages-set-and-logging.md)) and raises
     nothing.
5. **Nothing writes the level to the file.** `supervisor.toml` stays as the operator wrote it.

**Out of scope:**

- a Client with `server_manages_set` false, whose Client Agent takes no remote configuration
  ([CLT-server-manages-set-and-logging §14](CLT-server-manages-set-and-logging.md));
- the log level of a Managed Process;
- filters per module or per target.

## Latitude

None.

## Alternatives considered

- **A level without a time limit.** Simpler, and a forgotten `debug` fills the disk of a host
  nobody watches. The human chose the bound.
- **A command on the host.** No new remote surface, and still a login to every host.
- **A custom OpAMP message.** The human ruled protocol extensions out.
- **A level key in the file, changed by the offer.** The offer would then rewrite a part of the
  file the operator owns, which
  [CLT-server-manages-set-and-logging](CLT-server-manages-set-and-logging.md) keeps apart.
- **Doing nothing.** A fault on a remote host stays unexplained until someone logs in.

## Sources / Prior art

- [CLT-installed-service-capped-log §20](CLT-installed-service-capped-log.md), the log and its
  level.
- [CLT-server-manages-set-and-logging §1](CLT-server-manages-set-and-logging.md),
  [CLT-server-manages-set-and-logging §28](CLT-server-manages-set-and-logging.md).
- `tracing-subscriber`, `reload::Layer`, which swaps a filter at run time:
  <https://docs.rs/tracing-subscriber/latest/tracing_subscriber/reload/index.html>.
- Envoy's `/logging` admin endpoint changes the level at run time without a restart.

## Consequences

- Positive: an operator sees `debug` from a remote Client for an hour, from the Server, without a
  login.
- Negative / trade-offs: the Server keeps the Configuration with the level after it ran out, and
  the status stays `APPLIED`. To raise it again, the operator changes the Configuration. The
  bounded log of `[logging]` still holds while the level is raised.
- Follow-ups: none.

## Enforcement

These tests carry `Verifies: CLT-log-level-raised-remotely`:

- [`crates/fleet-agent/src/reconfigure.rs`](../../crates/fleet-agent/src/reconfigure.rs):
  - `an_offered_level_is_applied_and_falls_back_after_its_time` (clauses 1 to 3), under a paused
    clock;
  - `an_unknown_level_fails_the_offer_before_anything_stops` (clause 1);
  - `a_stored_offer_raises_no_level_at_start` (clause 4);
  - `an_applied_level_leaves_the_file_unchanged` (clause 5).
- [`crates/fleet-agent/src/config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs):
  `a_remote_level_time_of_zero_is_refused` (clause 2).
