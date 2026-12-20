# Credentials a host uses for its own services and for those it reaches

**Kind:** idea.

**Observed.** A Managed Process may need a credential, for the host it runs on or for a service the
host reaches: a database, a device, an API. G-18 says that host-side parameters, secrets among
them, are filled in on the host and reach the Server only masked. No ADR decides how:
[SRV-deployments-and-pinned-rollouts](../adr/SRV-deployments-and-pinned-rollouts.md) leaves
parameters out of scope, and the traceability check names G-18 as the one criterion without a
test. Today an operator writes such a value into `supervisor.toml` or a file on each host.

**Idea.** A credential never passes the Server in plaintext.

- The Server hands out a reference to a secret by its name. The Client fills it in on the host,
  and reports it masked.
- Where the service accepts it, the host proves who it is and no secret exists: mutual TLS with a
  key that stays on the host, Kerberos, or a signed assertion. Its certificates come from a CA
  apart from the fleet's, so that a service does not join the fleet's trust boundary.
- Where the service knows only a shared secret, it lies sealed on the host: systemd credentials
  with a TPM, DPAPI, or the keychain of macOS.
- SPIFFE and OpenBao or Vault are possible sources behind a port, and no dependency.

**Open.** Which services it concerns, and whether the operator already runs Vault, Kerberos or
SPIFFE.
