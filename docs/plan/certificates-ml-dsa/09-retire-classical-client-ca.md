# Ticket: The operator sees who still holds a classical certificate and retires the classical client CA

## What to build

`server pki status` opens the configured store read-only and reads the register. For each client CA
it prints the number of valid host certificates it issued. For each classical client CA it names
each Host that still holds a valid certificate of it, with the Agents that Host speaks for. It tells
Hosts whose newest valid certificate is ML-DSA from those still classical. It names each pending
move and marks every further move of a Host that has moved. It says that certificates the Server did
not sign are not counted. Those Hosts and pending moves change no exit code; a store it cannot read
makes it warn and exit `1` at least, while it still prints the certificates' ends. `opamp-fleetctl
pki retire-classical-client-ca` writes a client CA file without the classical client CAs and a
`[client_ca]` fragment without the classical key, overwriting nothing. After the operator puts that
file into the Server's and each Gateway's `client_ca_file` and removes the classical key, a
classical certificate fails the handshake and a classical request is refused. The manual states the
window until the retirement and that foreign agents without an ML-DSA certificate then lose access,
and that an operator credential taken over the classical Operator plane still admits a host after
it. It tells the operator how to answer a further move: revoke the ML-DSA certificate of the earlier
move and approve the move whose key fingerprint the real host logged, and that a replaced entry
answers `404`. H20's third step is marked taken, and `docs/CONFORMANCE.md` names the signature
scheme. `[client_ca] cert_file` becomes optional, so a `[client_ca]` that names only the ML-DSA
pair is allowed and signs ML-DSA requests alone
([SEC-agent-plane-ml-dsa-chains §6](../../adr/SEC-agent-plane-ml-dsa-chains.md)); ticket 04 left it
required.

## Acceptance criteria

- [ ] Given a fleet with Hosts on both kinds, when `server pki status` runs, then it prints the
      counts per client CA, names each Host whose newest valid certificate is classical with its
      Agents, counts those whose newest is ML-DSA apart, and its exit code is that of the
      certificates' ends alone.
- [ ] Given a pending first move and a further move of a Host that has moved, when `server pki
      status` runs, then it names both with the end of the certificate each renews, marks the
      further one, and its exit code is that of the certificates' ends alone.
- [ ] Given a fleet with no classical certificate left in the register, when `server pki status`
      runs, then it says so for each classical client CA and says that certificates the Server
      did not sign are not counted.
- [ ] Given a store `server pki status` cannot read, when it runs, then it prints the ends,
      warns naming the store, and exits `1`, or `2` when a certificate has ended.
- [ ] Given a Server directory with both client CAs, when `pki retire-classical-client-ca` runs,
      then it writes the file and the fragment under new names and overwrites nothing.
- [ ] Given a Server and a Gateway restarted on that file and fragment, when a classical client
      certificate is presented to either, then the handshake fails, and an ML-DSA one is admitted.
- [ ] Given that Server, when a classical request arrives, then it is answered `BadRequest`
      naming the missing CA.
- [ ] Given `[client_ca]` with its ML-DSA pair that still names a classical key whose CA is not in
      `client_ca_file`, when the Server starts, then it refuses, naming both keys.
- [ ] Given the classical CA put back into the file, when the Server restarts, then classical
      certificates are admitted again.
- [ ] Given a `[client_ca]` that names only `cert_file_ml_dsa` and `key_file_ml_dsa`, when the
      Server starts, then it starts and signs ML-DSA requests, and given a `[client_ca]` that names
      neither a classical key nor the ML-DSA pair, then it refuses, naming the keys.

## Read first

- Touches: `crates/fleet-server/src/pki.rs`, `crates/fleet-server/src/main.rs`,
  `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/ca.rs` (a `[client_ca]` without
  a classical CA), `config/server.toml`, `crates/fleet-server/src/revocation.rs` (the register's
  reads), `crates/fleet-tools/src/pki.rs`, `crates/fleet-server/tests/pki_cli.rs`,
  `crates/fleet-server/tests/mutual_tls.rs`, `crates/fleet-agent/tests/gateway_revocation_e2e.rs`,
  `docs/manual/server.md`, `docs/manual/upgrade.md`, `docs/HARDENING.md`, `docs/CONFORMANCE.md`,
  `docs/ARCHITECTURE.md`, `CHANGELOG.md`.
- The record: [SEC-agent-plane-ml-dsa-chains §19](../../adr/SEC-agent-plane-ml-dsa-chains.md) and
  [SEC-agent-plane-ml-dsa-chains §20](../../adr/SEC-agent-plane-ml-dsa-chains.md);
  [OPS-operator-program-fleetctl §22](../../adr/OPS-operator-program-fleetctl.md);
  [SRV-state-stores-contract-pair](../../adr/SRV-state-stores-contract-pair.md) on the register and
  the Hosts.
- Golden path: `server pki status` as it stands, and how `migrate-to-postgres` opens a store from
  the configuration.
- Seam: the Server's `pki` CLI test, its mutual-TLS test, and the Gateway's revocation e2e.

## Blocked by

- docs/plan/certificates-ml-dsa/07-gateway-both-legs.md
- docs/plan/certificates-ml-dsa/08-fleetctl-ml-dsa-set.md

## Mode

with the human — nothing runs unattended
([DEV-maintainer-decides-agents-implement §5](../../adr/DEV-maintainer-decides-agents-implement.md)),
and a retirement taken on a wrong count locks Hosts and foreign agents out of the fleet.
