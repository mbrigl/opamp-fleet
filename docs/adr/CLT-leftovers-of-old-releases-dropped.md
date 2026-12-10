# CLT-leftovers-of-old-releases-dropped: The Client drops the paths it keeps for 0.8.8, for `client.toml` and for `[self_update]`

- **Status:** 🟢 accepted
- **Date:** 2026-12-10
- **Deciders:** Markus Brigl
- **Applies to:** the clauses this decision hands to CLT-self-update-one-lifecycle and CLT-installed-service-capped-log: the 0.8.8 marker and outcome in crates/fleet-agent/src/packages/update/installer.rs, the `client.toml` check in crates/fleet-agent/src/config/file.rs, the `[self_update]` refusal in crates/fleet-agent/src/config/mod.rs, and the `service` module's description
- **Supersedes:** [CLT-self-update-one-lifecycle](CLT-self-update-one-lifecycle.md),
  [CLT-installed-service-capped-log](CLT-installed-service-capped-log.md)

## Context

The Client keeps three paths for hosts on old releases:

- [CLT-self-update-one-lifecycle §25](CLT-self-update-one-lifecycle.md) reads the probation marker
  that a self-update started by 0.8.8 leaves, and
  [CLT-self-update-one-lifecycle §35](CLT-self-update-one-lifecycle.md) writes the outcome file
  0.8.8 reads after a rollback to it. Its Consequences name the follow-up: remove both once 0.8.8
  is no longer a source of a self-update.
- [CLT-installed-service-capped-log §8](CLT-installed-service-capped-log.md) refuses to start when
  `supervisor.toml` is missing and a `client.toml` sits beside it. The file was renamed in 0.4.2.
- [CLT-self-update-one-lifecycle §2](CLT-self-update-one-lifecycle.md) refuses a `[self_update]`
  section with a message of its own that names `[packages] self_update`. The section was replaced
  in 0.5.1.

On 2026-12-05 the human decided to drop all three. No host runs 0.8.8 any more. Each path keeps
code, a test and a clause alive for a release long gone.
[CLT-installed-service-capped-log §1](CLT-installed-service-capped-log.md) also still names a
`ServiceControl` seam that the self-update depends on; the trait went in #266 and #267.

This ADR is the vehicle of the normalization of 2026-12-10, after the precedent of 2026-12-03.
Once a human accepts it, the record step restates the two records it supersedes with the clauses
below, keeping their identifiers and clause numbers, and deletes this ADR.

## Decision

We will drop the Client's paths for a self-update 0.8.8 started, for a `client.toml` beside a
missing `supervisor.toml`, and the own message for a `[self_update]` section.

1. **No path for 0.8.8.** A start reads no `update-marker.json`, and a rollback writes no
   `update-outcome.json`. The Client reads no file of an earlier version.
   [CLT-self-update-one-lifecycle §25 and §35](CLT-self-update-one-lifecycle.md) say so in one
   sentence each and keep their numbers. A host still on 0.8.8 updates to a release from 0.8.9 to
   0.8.11 first, as the upgrade page of the manual says.
2. **No check for `client.toml`.** A missing `supervisor.toml` is handled as every missing
   configuration is: the Client comes up on defaults, says so, and manages nothing. The bullet goes
   from [CLT-installed-service-capped-log §8](CLT-installed-service-capped-log.md); "the loader
   reads no configuration file but the one it is given" stays.
3. **No own message for `[self_update]`.** The section still fails the load, as every unknown
   section of `supervisor.toml` does, by the parser's message that names the unknown field.
   [CLT-self-update-one-lifecycle §2](CLT-self-update-one-lifecycle.md) keeps the refusal and its
   reason and loses the message of its own.
4. **No `ServiceControl` seam.** The bullet goes from
   [CLT-installed-service-capped-log §1](CLT-installed-service-capped-log.md). The self-update
   starts and stops the service through the service module's functions.

**Out of scope:** nothing beyond the sentence above. The `[auth]` notice stays (human, 2026-12-05).

## Latitude

None.

## Alternatives considered

- **Keep the paths for good.** Each costs code and a test for a release no host runs; the
  0.8.8 path alone is about 290 lines.
- **Drop the `[self_update]` refusal as well and ignore the section.** A written
  `enabled = false` would turn into consent the moment a key is set;
  [CLT-self-update-one-lifecycle §2](CLT-self-update-one-lifecycle.md) refuses it for that reason,
  and the parser's refusal keeps it.

## Sources / Prior art

- The human's list for the next normalization, 2026-12-05.
- Commit f94464c0c (branch `normalize/client-leftovers`, 2026-12-05): the code of clause 1.

## Consequences

- Positive: the self-update installer loses its 0.8.8 path; the configuration loader loses two
  special cases.
- Negative / trade-offs: a host on 0.8.8 can no longer update straight to 0.8.12 or later. A host
  that still has only a `client.toml` comes up on defaults and manages nothing, with the notice of a
  missing configuration as the only sign. An operator with a leftover `[self_update]` reads the
  parser's message instead of the name of the key that replaces it.
- Follow-ups: none.

## Enforcement

- `self_update_e2e.rs` and the installer's tests in
  [`installer.rs`](../../crates/fleet-agent/src/packages/update/installer.rs) drive a self-update
  and its rollback with no 0.8.8 file.
- `a_self_update_section_fails_the_load_naming_the_packages_key` in
  [`config/mod.rs`](../../crates/fleet-agent/src/config/mod.rs) loads each form of the section and
  finds the parser's unknown-field message; the record step renames it to
  `a_self_update_section_fails_the_load_as_unknown`. The record step deletes
  `the_configurations_old_name_beside_the_new_one_is_refused_rather_than_defaulted` with the
  check it drives.
- The record step renames `allowed_sources_fails_the_load_naming_the_key_as_removed` to
  `allowed_sources_fails_the_load_naming_the_key_as_unknown`, the message it checks, in the test and
  in PKG-signed-packages-and-delivery.
