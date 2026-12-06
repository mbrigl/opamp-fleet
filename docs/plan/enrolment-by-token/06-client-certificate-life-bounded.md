# Ticket: The Server refuses a client certificate life above 90 days

## What to build

Q-7's bound. The Server refuses `[client_ca] validity_days` above 90 at startup, naming the
setting, for the classical and the ML-DSA-65 client certificate alike. The manual and the upgrade
notes say a `server.toml` with a longer life has to be changed before the upgrade.

What the Server does today, from the backlog entry `client-certificate-life-uncapped`, which this
ticket replaces:

- `crates/fleet-server/src/config.rs` refuses `[client_ca] validity_days = 0` and nothing above it,
  so `validity_days = 3650` starts and issues certificates that live ten years.
- `crates/fleet-server/src/ca.rs` signs for `validity_days` as configured, for the classical and
  the ML-DSA-65 client certificate alike.
- The bootstrap certificate is capped already: `MAX_VALIDITY_DAYS = 90` in
  `crates/fleet-server/src/bootstrap.rs`.

Also observed there:
[SEC-admission-by-client-certificate §8](../../adr/SEC-admission-by-client-certificate.md) says that
with 30 days "a host
offline for a fortnight still renews on its own". The Client renews at two thirds of the life
(`RENEW_AFTER` in `crates/fleet-agent/src/csr.rs`), so a host that leaves just before that has ten
days. The record that decides the bound corrects that sentence too.

## Acceptance criteria

- [ ] Given `[client_ca] validity_days = 91`, when the Server starts, then it fails, naming
      `[client_ca] validity_days` and the bound.
- [ ] Given `validity_days = 90`, when the Server issues a client certificate, then it ends 90 days
      after it is issued.
- [ ] Given a build with `post-quantum`, when it issues an ML-DSA-65 client certificate, then the
      same bound holds.
- [ ] Given the upgrade notes and the changelog, when an operator reads them, then they name the
      refusal and the fix.

## Read first

- Touches: `crates/fleet-server/src/config.rs`, `crates/fleet-server/src/ca.rs`,
  `docs/manual/server.md`, `docs/manual/upgrade.md`, `CHANGELOG.md`.
- The record:
  [SEC-admission-by-client-certificate §8](../../adr/SEC-admission-by-client-certificate.md);
  SEC-agent-plane-ml-dsa-chains; Q-1 and
  Q-7 of the specification.
- Golden path: how `[client_ca] validity_days = 0` is refused today.
- Seam: the configuration tests of the Server.

## Blocked by

- None (can start immediately)

## Mode

with the human. It starts only once the human has landed Q-7 and decided whether the bound needs a
record of its own or an amendment of SEC-admission-by-client-certificate. The refusal breaks a
configuration that starts today, and the record behind it is the human's to choose.
