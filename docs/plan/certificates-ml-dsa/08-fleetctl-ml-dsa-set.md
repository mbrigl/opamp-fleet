# Ticket: `opamp-fleetctl pki` makes the ML-DSA set for a new fleet and adds it to an existing one

## What to build

`pki init --ml-dsa` also makes the ML-DSA server CA, the ML-DSA client CA and the ML-DSA server
certificate. `server-ca.pem` holds both server CAs, the classical one first, and `client-cas.pem`
both client CAs; the fragments name the `_ml_dsa` keys. With `--ca-keys-on-token`, `pki
token-init --ml-dsa` makes the classical client CA on the token and the ML-DSA client CA as files
(`client-ca-ml-dsa.pem`, `client-ca-ml-dsa-key.pem`), and writes `client-cas.pem`. `pki
server-cert --ml-dsa` signs an ML-DSA server certificate for the Server or a Gateway. `pki
add-ml-dsa` adds the set to an existing fleet, writing `server-cas.pem`, `client-cas.pem` and
fragments and overwriting nothing. `pki status` reads every CA of the bundle. The manual's page on
the move names the order of clause 11 of the record (the Server, then each Gateway, then the
hosts), the edit of a host's copied `server-ca.pem`, that third-party mirrors and the Client's own
telemetry need no ML-DSA chain, and that a Server rollback cuts off every host that holds the
anchor. The human reviews that page; no test reads its prose.

## Acceptance criteria

- [ ] Given `pki init --ml-dsa`, when it runs, then both directories hold the classical and the
      ML-DSA files, and a Server configured from its fragment presents the ML-DSA chain to a
      client that trusts the new `server-ca.pem`.
- [ ] Given `pki init --ml-dsa --ca-keys-on-token` and then `pki token-init --ml-dsa`, when both
      have run, then the token holds the classical client CA's key, `--out` holds
      `client-ca-ml-dsa.pem`, `client-ca-ml-dsa-key.pem` and `client-cas.pem`, and a Server
      configured from both fragments starts.
- [ ] Given an existing fleet's directories, when `pki add-ml-dsa` runs, then it writes the ML-DSA
      set, `server-cas.pem`, `client-cas.pem` and fragments, and a Server configured from them
      starts and serves both chains.
- [ ] Given a file that `add-ml-dsa`, `token-init --ml-dsa` or `server-cert --ml-dsa` would write
      and that exists, when the command runs, then it refuses before writing anything, naming the
      file.
- [ ] Given `pki server-cert --ml-dsa`, when it runs, then the certificate is an ML-DSA-65
      `serverAuth` leaf of the ML-DSA server CA, with the names asked for and the loopback
      addresses, and it ends no later than its CA.
- [ ] Given `pki status` over an offline directory whose `server-ca.pem` holds both server CAs,
      when it runs, then it prints the end of both.
- [ ] Given a build without the feature, when any `--ml-dsa` option or `add-ml-dsa` is used, then
      it is refused naming the feature.
- [ ] Given each new command, when it writes, then every directory it creates is `0700` and every
      key it writes is `0600`.
- [ ] Given every existing `pki` test, when it runs in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-tools/src/pki.rs`, `crates/fleet-tools/src/main.rs`,
  `crates/fleet-tools/Cargo.toml`, `crates/fleet-tools/tests/`, `scripts/dev-pki.sh`,
  `docs/manual/setup.md`, `docs/manual/tools.md`, `docs/manual/upgrade.md`,
  `docs/manual/client-install.md`, `CHANGELOG.md` (under *Changed*: `pki init --ml-dsa` now
  also makes the ML-DSA CAs and server certificate).
- The record: [SEC-agent-plane-ml-dsa-chains §4](../../adr/SEC-agent-plane-ml-dsa-chains.md) to
  [SEC-agent-plane-ml-dsa-chains §7](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §16](../../adr/SEC-agent-plane-ml-dsa-chains.md) to
  [SEC-agent-plane-ml-dsa-chains §18](../../adr/SEC-agent-plane-ml-dsa-chains.md);
  [OPS-operator-program-fleetctl §5](../../adr/OPS-operator-program-fleetctl.md) to
  [OPS-operator-program-fleetctl §15](../../adr/OPS-operator-program-fleetctl.md).
- Golden path: `pki init`, `pki token-init` and `pki server-cert` as they stand, and
  `init --ml-dsa` for the package key.
- Seam: the `pki` tests of `opamp-fleetctl`, and one test that starts a Server from the fragment
  and connects to it with an `opamp` client.

## Blocked by

- docs/plan/certificates-ml-dsa/04-server-signs-serves-ml-dsa.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and an operator follows these files and the manual's order on a live fleet; a host given the
anchor before its hops serve the ML-DSA chain is cut off.

## Where it stands (stopped 2026-12-06)

The session stopped before writing code: two existing assertions have to change, and the human's
rule for this ticket lets an existing test change only mechanically.

- `the_program_has_two_trees_holding_the_operator_commands` in `crates/fleet-tools/src/main.rs`
  asserts the exact list of `pki` subcommands. Clause 18 of the record adds `pki add-ml-dsa`, and
  the criteria want it refused in a default build naming the feature, so it is a subcommand in
  both builds. No form of the command keeps the list as it is. The proposal: add `"add-ml-dsa"` to
  the asserted list, after `"server-cert"`.
- `init_with_ml_dsa_makes_the_second_key_pair_into_the_fleet_files` in
  `crates/fleet-tools/src/pki.rs` asserts the exact files of `--offline-dir` after
  `init_with(&options, true)`. Clause 16 makes `--ml-dsa` also write `server-ca-ml-dsa.pem` and
  `server-ca-ml-dsa-key.pem` there. Two ways, for the human to choose:
  - (a) add the two files to the asserted list. The test then pins what `pki init --ml-dsa` does;
  - (b) keep the flag of `init_with` for the package key alone, and give `InitOptions` a new field
    for the ML-DSA certificates, which `--ml-dsa` sets with it. No assertion changes, a new field
    joins the helper's struct literal. The test then pins a combination the command line no
    longer makes.

  The session recommends (a).

Questions found while reading, to answer with the above:

- **A host with the anchor is held to the ML-DSA chain on every connection verified against
  `[tls] ca_file`.** `crates/fleet-agent/src/tls.rs` builds every `ClientTls` with
  `exempt: false`. The Client's own telemetry (`telemetry.rs`, `exporter_client`) and a download
  from a third-party mirror (`tls::trust`) are therefore strict too, as the backlog entry
  `fleet-move-to-ml-dsa-deferred` says. The ticket's prose "third-party mirrors and the Client's
  own telemetry need no ML-DSA chain" holds for the mirror and the collector, not for the host.
  A Gateway takes no ML-DSA pair yet (no `cert_file_ml_dsa` in `crates/fleet-agent/`), so a host
  behind one is cut off by the anchor. The proposal: the manual says to give no host the anchor
  while it reaches its Server through a Gateway, sends its own telemetry to a collector with a
  classical chain verified against that file, or downloads from such a mirror.
- **`pki init --ml-dsa` gives every new host the anchor.** Clause 16 puts both server CAs into
  `server-ca.pem`, which `supervisor.toml.fragment` names. With the point above, a new fleet made
  with `--ml-dsa` cannot run a Gateway, nor a classical collector or mirror. Keep clause 16 as it
  stands and say so in the manual, or have `init --ml-dsa` write the bundle as `server-cas.pem`
  beside a classical `server-ca.pem`, as `add-ml-dsa` does? The second departs from clause 16.
- **`pki server-cert --ml-dsa` for a Gateway.** Clause 17 makes it for the Server or a Gateway, and
  no Gateway loads it yet. The proposal: the command makes it as clause 17 says. Its output names
  the Server's `[tls]` keys, and the manual says a Gateway takes none until the deferred work
  lands.
- **The fragments of `add-ml-dsa`.** `init` already wrote `server.toml.fragment` and
  `supervisor.toml.fragment` into the two directories, and nothing is overwritten. The proposal:
  `server-ml-dsa.toml.fragment`, naming `[tls] client_ca_file = client-cas.pem`, the `[tls]` and
  `[client_ca]` `_ml_dsa` keys; and `supervisor-ml-dsa.toml.fragment`, naming `[tls] ca_file =
  server-cas.pem` under `--host-path`.
- **What `add-ml-dsa` reads.** The proposal: `--offline-dir` (it reads `server-ca.pem` whole into
  `server-cas.pem` and writes the ML-DSA server CA there), `--server-dir` (it writes the ML-DSA
  client CA, the ML-DSA server certificate and `client-cas.pem` there), and `--client-ca-file`,
  the Server's current `[tls] client_ca_file`, by default `client-ca.pem` in `--server-dir`. It
  takes `--name`, `--server-path`, `--host-path`, `--product`, `--organization`,
  `--organizational-unit`, `--ca-days` and `--server-days` as `init` does.
- **The product's length.** `--product` takes up to 40 characters. `<product> ML-DSA Client
  Certificate` then reaches 66, past the 64 the Server holds a leaf's common name to
  ([OPS-operator-program-fleetctl §19](../../adr/OPS-operator-program-fleetctl.md)), so
  the Server would refuse the ML-DSA client CA `init` made. The proposal: with `--ml-dsa`, `init`,
  `token-init` and `add-ml-dsa` refuse a product over 38 characters before making anything.
- **Where the manual's page on the move goes.** The Touches name no new page. The proposal: a
  section "ML-DSA-65 certificates" under step 6 of `docs/manual/setup.md`, linked from
  `tools.md`, `client-install.md` (the edit of the copied `server-ca.pem`) and `upgrade.md` (the
  Server rollback).
- **`pki status`.** The proposal: it reads every CA of `server-ca.pem`, and `server-ca-ml-dsa.pem`
  where that file holds a CA `server-ca.pem` does not, as after `add-ml-dsa`.
