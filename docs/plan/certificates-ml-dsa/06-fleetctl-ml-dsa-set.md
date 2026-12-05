# Ticket: `opamp-fleetctl pki` makes the ML-DSA set for a new fleet and adds it to an existing one

## What to build

`pki init --ml-dsa` also makes the ML-DSA server CA, the ML-DSA client CA and the ML-DSA server
certificate; `server-ca.pem` holds both server CAs and the Server's client CA file both client
CAs; the fragments name the `_ml_dsa` keys. `pki server-cert --ml-dsa` signs an ML-DSA server
certificate for the Server or a Gateway. `pki add-ml-dsa` adds the set to an existing fleet,
writing new trust files and fragments and overwriting nothing. `pki status` reads the ML-DSA
server CA's end. The manual tells the operator the order of the move and how to roll back.

## Acceptance criteria

- [ ] Given `pki init --ml-dsa`, when it runs, then both directories hold the classical and the
      ML-DSA files, and a Server configured from its fragment presents the ML-DSA chain to a
      client that trusts the new `server-ca.pem`.
- [ ] Given `pki init --ml-dsa --ca-keys-on-token`, when it runs, then the ML-DSA client CA is a
      file in `--server-dir` and the fragment names it.
- [ ] Given an existing fleet's directories, when `pki add-ml-dsa` runs, then it writes the ML-DSA
      set, a `server-ca.pem` bundle and a client CA bundle under new names, and fragments, and a
      Server configured from them starts and serves both chains.
- [ ] Given a file that `add-ml-dsa` or `server-cert --ml-dsa` would write and that exists, when
      the command runs, then it refuses before writing anything, naming the file.
- [ ] Given `pki server-cert --ml-dsa`, when it runs, then the certificate is an ML-DSA-65
      `serverAuth` leaf of the ML-DSA server CA, with the names asked for and the loopback
      addresses, and it ends no later than its CA.
- [ ] Given a build without the feature, when any `--ml-dsa` option or `add-ml-dsa` is used, then
      it is refused naming the feature.
- [ ] Given every existing `pki` test, when it runs in both builds, then it passes unchanged.

## Read first

- Touches: `crates/fleet-tools/src/pki.rs`, `crates/fleet-tools/src/main.rs`,
  `crates/fleet-tools/Cargo.toml`, `crates/fleet-tools/tests/`, `scripts/dev-pki.sh`,
  `docs/manual/setup.md`, `docs/manual/tools.md`, `docs/manual/upgrade.md`,
  `docs/manual/client-install.md`.
- The record: [SEC-agent-plane-ml-dsa-chains](../../adr/SEC-agent-plane-ml-dsa-chains.md)
  clauses 4 to 7 and 16 to 18;
  [OPS-operator-program-fleetctl §5](../../adr/OPS-operator-program-fleetctl.md) to
  [OPS-operator-program-fleetctl §15](../../adr/OPS-operator-program-fleetctl.md).
- Golden path: `pki init` and `pki server-cert` as they stand, and `init --ml-dsa` for the package
  key.
- Seam: the `pki` tests of `opamp-fleetctl`, and one test that starts a Server from the fragment
  and connects to it with an `opamp` client.

## Blocked by

- docs/plan/certificates-ml-dsa/03-server-signs-serves-ml-dsa.md

## Mode

with the human — an operator follows these files and the manual's order on a live fleet; a host
given the anchor before its hop serves the ML-DSA chain is cut off.
