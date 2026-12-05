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
